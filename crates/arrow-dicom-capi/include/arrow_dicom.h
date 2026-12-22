/* C interface to arrow-dicom.
 *
 * Data is returned through the Arrow C stream interface, so any Arrow
 * implementation can consume it without copying:
 * https://arrow.apache.org/docs/format/CStreamInterface.html
 */
#ifndef ARROW_DICOM_H
#define ARROW_DICOM_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* The two blocks below are copied from the Arrow specification. The guards
 * let them coexist with the same definitions in other headers. */
#ifndef ARROW_C_DATA_INTERFACE
#define ARROW_C_DATA_INTERFACE

#define ARROW_FLAG_DICTIONARY_ORDERED 1
#define ARROW_FLAG_NULLABLE 2
#define ARROW_FLAG_MAP_KEYS_SORTED 4

struct ArrowSchema {
  const char* format;
  const char* name;
  const char* metadata;
  int64_t flags;
  int64_t n_children;
  struct ArrowSchema** children;
  struct ArrowSchema* dictionary;
  void (*release)(struct ArrowSchema*);
  void* private_data;
};

struct ArrowArray {
  int64_t length;
  int64_t null_count;
  int64_t offset;
  int64_t n_buffers;
  int64_t n_children;
  const void** buffers;
  struct ArrowArray** children;
  struct ArrowArray* dictionary;
  void (*release)(struct ArrowArray*);
  void* private_data;
};

#endif /* ARROW_C_DATA_INTERFACE */

#ifndef ARROW_C_STREAM_INTERFACE
#define ARROW_C_STREAM_INTERFACE

struct ArrowArrayStream {
  int (*get_schema)(struct ArrowArrayStream*, struct ArrowSchema* out);
  int (*get_next)(struct ArrowArrayStream*, struct ArrowArray* out);
  const char* (*get_last_error)(struct ArrowArrayStream*);
  void (*release)(struct ArrowArrayStream*);
  void* private_data;
};

#endif /* ARROW_C_STREAM_INTERFACE */

/* Status codes returned by functions in this header. */
#define ARROW_DICOM_OK 0
#define ARROW_DICOM_INVALID_ARGUMENT 1
#define ARROW_DICOM_INTERNAL_ERROR 2

/* Flags for arrow_dicom_read_files. */
#define ARROW_DICOM_INCLUDE_PIXEL_DATA 1u
/* Accept a fixed set of deviations from the standard, and record each one in
 * the `deviations` column. Without this flag such files are refused. */
#define ARROW_DICOM_TOLERANT 2u

/* Version of the library, such as "0.1.0". Never freed by the caller. */
const char* arrow_dicom_version(void);

/* Create a stream over the data elements of `path_count` files.
 *
 * `paths` holds UTF-8 strings, also on Windows. They are copied.
 * `flags` is 0 or a combination of the flags above.
 *
 * On ARROW_DICOM_OK, `out` holds a stream that the caller must release. On any
 * other status `out` is untouched.
 *
 * Files are opened lazily. A file that cannot be read makes `get_next` return
 * nonzero, and `get_last_error` then names the file and the reason. The stream
 * must not be used after that, other than to release it.
 */
int32_t arrow_dicom_read_files(const char* const* paths, size_t path_count,
                               uint32_t flags, struct ArrowArrayStream* out);

#ifdef __cplusplus
}
#endif

#endif /* ARROW_DICOM_H */

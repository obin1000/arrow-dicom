/* Uses the C interface the way a consumer without an Arrow library would. */
#include "arrow_dicom.h"

#include <stdio.h>
#include <string.h>

#define CHECK(condition)                                        \
  do {                                                          \
    if (!(condition)) {                                         \
      fprintf(stderr, "line %d: %s\n", __LINE__, #condition);   \
      return 1;                                                 \
    }                                                           \
  } while (0)

int main(int argc, char** argv) {
  CHECK(argc == 3);
  const char* paths[] = {argv[1], "does-not-exist.dcm"};
  struct ArrowArrayStream stream;
  struct ArrowSchema schema;
  struct ArrowArray batch;

  CHECK(strlen(arrow_dicom_version()) > 0);
  CHECK(arrow_dicom_read_files(NULL, 1, 0, &stream) == ARROW_DICOM_INVALID_ARGUMENT);
  CHECK(arrow_dicom_read_files(paths, 1, 0, NULL) == ARROW_DICOM_INVALID_ARGUMENT);
  CHECK(arrow_dicom_read_files(paths, 1, 4, &stream) == ARROW_DICOM_INVALID_ARGUMENT);

  CHECK(arrow_dicom_read_files(paths, 2, 0, &stream) == ARROW_DICOM_OK);
  CHECK(stream.get_schema(&stream, &schema) == 0);
  CHECK(schema.n_children == 12);
  CHECK(strcmp(schema.children[4]->name, "tag") == 0);
  CHECK(strcmp(schema.children[4]->format, "I") == 0);
  schema.release(&schema);

  CHECK(stream.get_next(&stream, &batch) == 0);
  CHECK(batch.length == 3);
  const uint32_t* tags = (const uint32_t*)batch.children[4]->buffers[1];
  CHECK(tags[0] == 0x00020000u);
  CHECK(tags[2] == 0x00100010u);
  batch.release(&batch);

  /* The second file is missing: reported, not skipped. */
  CHECK(stream.get_next(&stream, &batch) != 0);
  CHECK(strstr(stream.get_last_error(&stream), "does-not-exist.dcm") != NULL);
  stream.release(&stream);

  /* An odd length is refused, or accepted and recorded, as asked. */
  const char* odd[] = {argv[2]};
  CHECK(arrow_dicom_read_files(odd, 1, 0, &stream) == ARROW_DICOM_OK);
  CHECK(stream.get_next(&stream, &batch) != 0);
  stream.release(&stream);
  CHECK(arrow_dicom_read_files(odd, 1, ARROW_DICOM_TOLERANT, &stream) == ARROW_DICOM_OK);
  CHECK(stream.get_next(&stream, &batch) == 0);
  const struct ArrowArray* deviations = batch.children[11];
  CHECK(deviations->null_count == 2);
  const int32_t* offsets = (const int32_t*)deviations->children[0]->buffers[1];
  CHECK(deviations->children[0]->length == 1);
  CHECK(strncmp((const char*)deviations->children[0]->buffers[2], "odd_length",
                (size_t)offsets[1]) == 0);
  batch.release(&batch);
  stream.release(&stream);
  return 0;
}

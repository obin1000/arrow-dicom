// C++17 interface to arrow-dicom. Header only, on top of arrow_dicom.h.
#ifndef ARROW_DICOM_HPP
#define ARROW_DICOM_HPP

#include <optional>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

#include "arrow_dicom.h"

namespace arrow_dicom {

class Error : public std::runtime_error {
  using std::runtime_error::runtime_error;
};

// Owns an ArrowSchema, ArrowArray or ArrowArrayStream and releases it once.
template <typename T>
class Owned {
 public:
  Owned() = default;
  ~Owned() { reset(); }
  Owned(Owned&& other) noexcept : raw_(std::exchange(other.raw_, T{})) {}
  Owned& operator=(Owned&& other) noexcept {
    if (this != &other) {
      reset();
      raw_ = std::exchange(other.raw_, T{});
    }
    return *this;
  }
  Owned(const Owned&) = delete;
  Owned& operator=(const Owned&) = delete;

  // Pass this to importers such as arrow::ImportRecordBatchReader. They take
  // over the contents and leave this object empty.
  T* get() { return &raw_; }
  T* operator->() { return &raw_; }

 private:
  void reset() {
    if (raw_.release != nullptr) raw_.release(&raw_);
  }
  T raw_{};
};

// Stream of record batches. Created by one of the readers below.
class Reader {
 public:
  Owned<ArrowSchema> schema() {
    Owned<ArrowSchema> out;
    check(stream_->get_schema(stream_.get(), out.get()));
    return out;
  }

  // Next batch, or nullopt at the end. Throws Error if a file is unreadable.
  std::optional<Owned<ArrowArray>> next() {
    Owned<ArrowArray> out;
    check(stream_->get_next(stream_.get(), out.get()));
    if (out->release == nullptr) return std::nullopt;
    return out;
  }

  // The underlying stream, for handing over to an Arrow implementation.
  ArrowArrayStream* stream() { return stream_.get(); }

 protected:
  Reader() = default;

  static std::vector<const char*> pointers(const std::vector<std::string>& strings) {
    std::vector<const char*> out;
    out.reserve(strings.size());
    for (const auto& string : strings) out.push_back(string.c_str());
    return out;
  }

  static void check_status(int32_t status) {
    if (status == ARROW_DICOM_INVALID_ARGUMENT)
      throw Error("arrow_dicom: a path or column is not valid UTF-8");
    if (status != ARROW_DICOM_OK) throw Error("arrow_dicom: internal error");
  }

  Owned<ArrowArrayStream> stream_;

 private:
  void check(int code) {
    if (code == 0) return;
    const char* message = stream_->get_last_error(stream_.get());
    throw Error(message != nullptr ? message : "arrow_dicom: unknown error");
  }
};

struct ReadOptions {
  // Copy pixel data into the `value` column.
  bool include_pixel_data = false;
  // Accept a fixed set of deviations from the standard, and record each one in
  // the `deviations` column. When false such files are refused.
  bool tolerant = false;
};

// One row per data element.
class ElementReader : public Reader {
 public:
  // `paths` are UTF-8, also on Windows. Files are opened lazily.
  explicit ElementReader(const std::vector<std::string>& paths,
                         ReadOptions options = {}) {
    const auto raw = pointers(paths);
    const uint32_t flags =
        (options.include_pixel_data ? ARROW_DICOM_INCLUDE_PIXEL_DATA : 0u) |
        (options.tolerant ? ARROW_DICOM_TOLERANT : 0u);
    check_status(
        arrow_dicom_read_elements(raw.data(), raw.size(), flags, stream_.get()));
  }
};

struct AttributeOptions {
  // Accept a fixed set of deviations from the standard, and record those that
  // matter in the `issues` column. When false such files are refused.
  bool tolerant = false;
  // Give a file that cannot be read a row with only `file` and `error`, and go
  // on. When false such a file makes next() throw.
  bool report_errors = false;
};

// A requested attribute. See arrow_dicom_read_attributes for the notation.
struct Column {
  Column(const char* request) : Column(std::string(request)) {}
  Column(std::string request) : attribute(request), name(std::move(request)) {}
  Column(std::string request, std::string column_name)
      : attribute(std::move(request)), name(std::move(column_name)) {}

  std::string attribute;
  std::string name;
};

// One row per file, with a typed column for each requested attribute.
class AttributeReader : public Reader {
 public:
  // `paths` are UTF-8, also on Windows. Files are opened lazily. Throws Error if
  // a request cannot work.
  AttributeReader(const std::vector<std::string>& paths,
                  const std::vector<Column>& columns,
                  AttributeOptions options = {}) {
    std::vector<const char*> attributes, names;
    for (const auto& column : columns) {
      attributes.push_back(column.attribute.c_str());
      names.push_back(column.name.c_str());
    }
    const auto raw = pointers(paths);
    const uint32_t flags =
        (options.tolerant ? ARROW_DICOM_TOLERANT : 0u) |
        (options.report_errors ? ARROW_DICOM_REPORT_ERRORS : 0u);
    char message[512] = "";
    const int32_t status = arrow_dicom_read_attributes(
        raw.data(), raw.size(), attributes.data(), names.data(), columns.size(),
        flags, stream_.get(), message, sizeof message);
    if (status == ARROW_DICOM_INVALID_COLUMN) throw Error(message);
    check_status(status);
  }
};

}  // namespace arrow_dicom

#endif  // ARROW_DICOM_HPP

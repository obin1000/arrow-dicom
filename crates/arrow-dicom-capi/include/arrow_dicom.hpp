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

struct ReadOptions {
  // Copy pixel data into the `value` column.
  bool include_pixel_data = false;
  // Accept a fixed set of deviations from the standard, and record each one in
  // the `deviations` column. When false such files are refused.
  bool tolerant = false;
};

// Stream of record batches with one row per data element.
class ElementReader {
 public:
  // `paths` are UTF-8, also on Windows. Files are opened lazily.
  explicit ElementReader(const std::vector<std::string>& paths,
                         ReadOptions options = {}) {
    std::vector<const char*> raw;
    raw.reserve(paths.size());
    for (const auto& path : paths) raw.push_back(path.c_str());
    const uint32_t flags =
        (options.include_pixel_data ? ARROW_DICOM_INCLUDE_PIXEL_DATA : 0u) |
        (options.tolerant ? ARROW_DICOM_TOLERANT : 0u);
    const int32_t status =
        arrow_dicom_read_files(raw.data(), raw.size(), flags, stream_.get());
    if (status == ARROW_DICOM_INVALID_ARGUMENT)
      throw Error("arrow_dicom: a path is not valid UTF-8");
    if (status != ARROW_DICOM_OK) throw Error("arrow_dicom: internal error");
  }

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

 private:
  void check(int code) {
    if (code == 0) return;
    const char* message = stream_->get_last_error(stream_.get());
    throw Error(message != nullptr ? message : "arrow_dicom: unknown error");
  }

  Owned<ArrowArrayStream> stream_;
};

}  // namespace arrow_dicom

#endif  // ARROW_DICOM_HPP

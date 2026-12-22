// Uses the C++ interface, including error reporting and move semantics.
#include "arrow_dicom.hpp"

#include <iostream>

#define CHECK(condition)                                               \
  do {                                                                 \
    if (!(condition)) {                                                \
      std::cerr << "line " << __LINE__ << ": " << #condition << '\n';  \
      return 1;                                                        \
    }                                                                  \
  } while (0)

int main(int argc, char** argv) {
  CHECK(argc == 3);
  arrow_dicom::ElementReader reader({argv[1]});
  auto schema = reader.schema();
  CHECK(schema->n_children == 12);

  auto batch = reader.next();
  CHECK(batch.has_value());
  auto moved = std::move(*batch);
  CHECK(moved->length == 3);
  CHECK(!reader.next().has_value());

  arrow_dicom::ReadOptions tolerant;
  tolerant.tolerant = true;
  arrow_dicom::ElementReader odd({argv[2]}, tolerant);
  CHECK(odd.next().has_value());

  arrow_dicom::ElementReader missing({"does-not-exist.dcm"});
  try {
    missing.next();
    CHECK(false);
  } catch (const arrow_dicom::Error& e) {
    CHECK(std::string(e.what()).find("does-not-exist.dcm") != std::string::npos);
  }
  return 0;
}

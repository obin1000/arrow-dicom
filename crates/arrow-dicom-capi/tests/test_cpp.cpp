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

  arrow_dicom::AttributeReader attributes({argv[1]}, {"PatientName", {"Rows", "rows"}});
  auto columns = attributes.schema();
  CHECK(columns->n_children == 5);
  CHECK(std::string(columns->children[2]->name) == "rows");
  auto row = attributes.next();
  CHECK(row.has_value() && (*row)->length == 1);
  CHECK(!attributes.next().has_value());

  arrow_dicom::AttributeOptions options;
  options.tolerant = true;
  options.report_errors = true;
  arrow_dicom::AttributeReader all({argv[2], "does-not-exist.dcm"}, {"PatientName", "Rows"},
                                   options);
  row = all.next();
  CHECK((*row)->length == 2);
  CHECK((*row)->children[1]->null_count == 1);  // the odd name is there
  CHECK((*row)->children[4]->null_count == 1);  // the missing file has an error

  try {
    arrow_dicom::AttributeReader({argv[1]}, {"PatientNam"});
    CHECK(false);
  } catch (const arrow_dicom::Error& e) {
    CHECK(std::string(e.what()).find("PatientNam") != std::string::npos);
  }
  return 0;
}

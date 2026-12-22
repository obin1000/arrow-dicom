# Builds the Rust library with cargo and exposes it as `arrow_dicom::arrow_dicom`.
# Use it from another project with add_subdirectory or FetchContent.
cmake_minimum_required(VERSION 3.22)
project(arrow_dicom LANGUAGES C CXX)

find_program(CARGO cargo REQUIRED)
set(cargo_target_dir "${CMAKE_CURRENT_BINARY_DIR}/cargo" CACHE PATH "Cargo output directory")
set(cargo_out "${cargo_target_dir}/release")

if(WIN32)
  set(library "${cargo_out}/arrow_dicom_c.dll")
  set(import_library "${cargo_out}/arrow_dicom_c.dll.lib")
elseif(APPLE)
  set(library "${cargo_out}/libarrow_dicom_c.dylib")
else()
  set(library "${cargo_out}/libarrow_dicom_c.so")
endif()

# Always run: cargo decides for itself what is out of date.
add_custom_target(arrow_dicom_cargo
  COMMAND "${CARGO}" build --release --locked --package arrow-dicom-capi
          --target-dir "${cargo_target_dir}"
  WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}"
  BYPRODUCTS "${library}" ${import_library}
  USES_TERMINAL)

add_library(arrow_dicom SHARED IMPORTED GLOBAL)
add_library(arrow_dicom::arrow_dicom ALIAS arrow_dicom)
add_dependencies(arrow_dicom arrow_dicom_cargo)
set_target_properties(arrow_dicom PROPERTIES
  IMPORTED_LOCATION "${library}"
  INTERFACE_INCLUDE_DIRECTORIES "${CMAKE_CURRENT_SOURCE_DIR}/include")
if(WIN32)
  set_target_properties(arrow_dicom PROPERTIES IMPORTED_IMPLIB "${import_library}")
elseif(APPLE)
  # The name set in build.rs. CMake adds the matching rpath to programs.
  set_target_properties(arrow_dicom PROPERTIES IMPORTED_SONAME "@rpath/libarrow_dicom_c.dylib")
else()
  set_target_properties(arrow_dicom PROPERTIES IMPORTED_SONAME "libarrow_dicom_c.so")
endif()

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  find_package(Python3 REQUIRED COMPONENTS Interpreter)
  set(samples "${CMAKE_CURRENT_BINARY_DIR}/sample.dcm" "${CMAKE_CURRENT_BINARY_DIR}/odd.dcm")
  execute_process(
    COMMAND "${Python3_EXECUTABLE}" "${CMAKE_CURRENT_SOURCE_DIR}/tests/make_sample.py" ${samples}
    COMMAND_ERROR_IS_FATAL ANY)

  add_executable(test_c tests/test_c.c)
  add_executable(test_cpp tests/test_cpp.cpp)
  target_compile_features(test_c PRIVATE c_std_11)
  target_compile_features(test_cpp PRIVATE cxx_std_17)
  foreach(name test_c test_cpp)
    target_link_libraries(${name} PRIVATE arrow_dicom::arrow_dicom)
    if(MSVC)
      target_compile_options(${name} PRIVATE /W4 /WX)
    else()
      target_compile_options(${name} PRIVATE -Wall -Wextra -Wpedantic -Werror)
    endif()
    add_test(NAME ${name} COMMAND ${name} ${samples})
    if(WIN32)
      set_tests_properties(${name} PROPERTIES
        ENVIRONMENT_MODIFICATION "PATH=path_list_prepend:${cargo_out}")
    endif()
  endforeach()
endif()

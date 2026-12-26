idf_component_register(SRCS "main.c" "lamp_frame.c" INCLUDE_DIRS "." WHOLE_ARCHIVE)

# CI can supply the cross-compiled archive from the runner outside the IDF container.
if(NOT RUST_APP_ARCHIVE)
    find_program(RUSTC rustc REQUIRED)
    set(RUST_APP_ARCHIVE "${CMAKE_CURRENT_BINARY_DIR}/liblamp_app.a")
    add_custom_command(OUTPUT "${RUST_APP_ARCHIVE}"
        COMMAND "${RUSTC}" --edition 2024 --crate-type staticlib
                --target riscv32imafc-unknown-none-elf -C panic=abort -C opt-level=s
                -D warnings "${CMAKE_CURRENT_SOURCE_DIR}/app.rs" -o "${RUST_APP_ARCHIVE}"
        DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/app.rs"
        VERBATIM)
    add_custom_target(lamp_app DEPENDS "${RUST_APP_ARCHIVE}")
    add_dependencies(${COMPONENT_LIB} lamp_app)
endif()
target_link_libraries(${COMPONENT_LIB} INTERFACE "${RUST_APP_ARCHIVE}")

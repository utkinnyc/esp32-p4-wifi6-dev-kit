idf_component_register(SRCS "main.c" "lamp_frame.c" INCLUDE_DIRS "." WHOLE_ARCHIVE)

# CI can supply the cross-compiled archive from the runner outside the IDF container.
if(NOT RUST_APP_ARCHIVE)
    find_program(CARGO cargo REQUIRED)
    set(TARGET_TRIPLE riscv32imafc-unknown-none-elf)
    set(RUST_TARGET_DIR "${CMAKE_CURRENT_BINARY_DIR}/cargo")
    set(RUST_APP_ARCHIVE "${RUST_TARGET_DIR}/${TARGET_TRIPLE}/release/liblamp_app.a")
    add_custom_command(OUTPUT "${RUST_APP_ARCHIVE}"
        COMMAND "${CMAKE_COMMAND}" -E env "RUSTFLAGS=-Dwarnings"
                "${CARGO}" build --release --locked --offline --target "${TARGET_TRIPLE}"
                --target-dir "${RUST_TARGET_DIR}"
        WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/.."
        DEPENDS app.rs codec.rs ../Cargo.toml ../Cargo.lock
                ../vendor/govee-h6076-core/Cargo.toml ../vendor/govee-h6076-core/src/lib.rs
                ../vendor/govee-h6076-core/src/session.rs
        VERBATIM)
    add_custom_target(lamp_app DEPENDS "${RUST_APP_ARCHIVE}")
    add_dependencies(${COMPONENT_LIB} lamp_app)
endif()
target_link_libraries(${COMPONENT_LIB} INTERFACE "${RUST_APP_ARCHIVE}")

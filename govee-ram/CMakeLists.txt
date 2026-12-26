cmake_minimum_required(VERSION 3.16)
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(govee_ram)
idf_component_get_property(hosted espressif__esp_hosted COMPONENT_LIB)
target_compile_definitions(${hosted} PRIVATE LOG_LOCAL_LEVEL=ESP_LOG_INFO)

# IDF defaults to writing the factory slot. Keep both profiles build-only.
add_custom_target(block_install
    COMMAND ${CMAKE_COMMAND} -E echo "Installation disabled to preserve the factory application"
    COMMAND ${CMAKE_COMMAND} -E false)
foreach(t flash app-flash bootloader-flash partition-table-flash otadata-flash)
    if(TARGET ${t})
        add_dependencies(${t} block_install)
        set_target_properties(${t} PROPERTIES IMAGES "" FLASH_FILE "" FLASH_ENTRY "")
    endif()
endforeach()

if(CONFIG_APP_BUILD_TYPE_APP_2NDBOOT)
    if(NOT CONFIG_PARTITION_TABLE_FILENAME STREQUAL "partitions.wall.csv" OR
       NOT CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE)
        message(FATAL_ERROR "Use the separate wall profile for a persistent build")
    endif()
    partition_table_add_check_size_target(check_wall_slot DEPENDS gen_project_binary
        BINARY_PATH "${CMAKE_BINARY_DIR}/${PROJECT_NAME}.bin"
        PARTITION_TYPE app PARTITION_SUBTYPE ota_0)
    add_dependencies(app check_wall_slot)
endif()

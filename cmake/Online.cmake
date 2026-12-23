# The online game. Its network library is written in Rust (online/crates/net) and built by cargo.
#
# Options:
#   ONLINE              build the client with the online game
#   ONLINE_RUST_TARGET  names of the platform for rustc, if the guess is wrong
#   ONLINE_RELEASE      number of the release, also from the environment, for .github/workflows/release.yml. The game replaces itself with a higher one
#   ONLINE_RELEASES_PAGE  where those are, for who publishes a game of their own

find_program(CARGO_EXECUTABLE cargo HINTS "$ENV{CARGO_HOME}/bin" "$ENV{HOME}/.cargo/bin" "$ENV{USERPROFILE}/.cargo/bin")
find_program(RUSTC_EXECUTABLE rustc HINTS "$ENV{CARGO_HOME}/bin" "$ENV{HOME}/.cargo/bin" "$ENV{USERPROFILE}/.cargo/bin")
mark_as_advanced(CARGO_EXECUTABLE RUSTC_EXECUTABLE)

# rust-version of online/Cargo.toml
set(ONLINE_MINIMUM_RUST "1.90")

function(online_guess_rust_targets result host)
    set(targets "")
    if(APPLE)
        set(architectures ${CMAKE_OSX_ARCHITECTURES})
        if(NOT architectures)
            set(architectures ${CMAKE_SYSTEM_PROCESSOR})
        endif()
        foreach(architecture ${architectures})
            string(REPLACE "arm64" "aarch64" architecture "${architecture}")
            list(APPEND targets "${architecture}-apple-darwin")
        endforeach()
    elseif(WIN32)
        if(CMAKE_SIZEOF_VOID_P EQUAL 4)
            set(architecture i686)
        elseif("${CMAKE_SYSTEM_PROCESSOR};${CMAKE_C_COMPILER_ARCHITECTURE_ID}" MATCHES "ARM64|arm64|aarch64")
            set(architecture aarch64)
        else()
            set(architecture x86_64)
        endif()
        if(MSVC)
            set(targets "${architecture}-pc-windows-msvc")
        elseif(architecture STREQUAL "aarch64" OR CMAKE_C_COMPILER_ID STREQUAL "Clang")
            set(targets "${architecture}-pc-windows-gnullvm")
        else()
            set(targets "${architecture}-pc-windows-gnu")
        endif()
    elseif(CMAKE_CROSSCOMPILING)
        set(targets "${CMAKE_SYSTEM_PROCESSOR}-unknown-linux-gnu")
    else()
        set(targets "${host}")
    endif()
    set(${result} "${targets}" PARENT_SCOPE)
endfunction()

# Sets ONLINE_PROBLEM to the reason why the library cannot be built, or to nothing
function(online_check_rust)
    set(ONLINE_PROBLEM "" PARENT_SCOPE)
    if(NOT CARGO_EXECUTABLE OR NOT RUSTC_EXECUTABLE)
        set(ONLINE_PROBLEM "cargo and rustc were not found, see https://rustup.rs" PARENT_SCOPE)
        return()
    endif()
    # in the directory of the workspace, which may choose its toolchain
    execute_process(COMMAND "${RUSTC_EXECUTABLE}" -vV WORKING_DIRECTORY "${PROJECT_SOURCE_DIR}/online"
        OUTPUT_VARIABLE version ERROR_QUIET)
    if(NOT version MATCHES "release: ([0-9.]+)")
        set(ONLINE_PROBLEM "${RUSTC_EXECUTABLE} does not work" PARENT_SCOPE)
        return()
    endif()
    if(CMAKE_MATCH_1 VERSION_LESS ONLINE_MINIMUM_RUST)
        set(ONLINE_PROBLEM "Rust ${ONLINE_MINIMUM_RUST} is needed, found ${CMAKE_MATCH_1}" PARENT_SCOPE)
        return()
    endif()
    string(REGEX MATCH "host: ([^\r\n]+)" ignored "${version}")
    set(targets ${ONLINE_RUST_TARGET})
    if(NOT targets)
        online_guess_rust_targets(targets "${CMAKE_MATCH_1}")
    endif()
    foreach(target ${targets})
        execute_process(COMMAND "${RUSTC_EXECUTABLE}" --print target-libdir --target ${target}
            WORKING_DIRECTORY "${PROJECT_SOURCE_DIR}/online"
            OUTPUT_VARIABLE directory ERROR_QUIET OUTPUT_STRIP_TRAILING_WHITESPACE)
        if(NOT directory OR NOT EXISTS "${directory}")
            set(ONLINE_PROBLEM "Rust cannot compile for ${target}, try: rustup target add ${target}" PARENT_SCOPE)
            return()
        endif()
    endforeach()
    set(ONLINE_RUST_TARGETS "${targets}" PARENT_SCOPE)
endfunction()

set(ONLINE_RUST_TARGET "" CACHE STRING "Rust target of the network library. Leave blank to guess it")
mark_as_advanced(ONLINE_RUST_TARGET)
if(DEFINED ENV{ONLINE_RELEASE})
    set(ONLINE_RELEASE "$ENV{ONLINE_RELEASE}")
endif()
set(ONLINE_RELEASE "0" CACHE STRING "Number of the release. 0 = compiled at home, never looks for a newer one")
set(ONLINE_RELEASES_PAGE "" CACHE STRING "Page of the last release. Leave blank for the one of the project")

if(NOT ${TARGET_PLATFORM} STREQUAL "default" OR NINTENDO_SWITCH)
    set(ONLINE_PROBLEM "the online game is only for desktop computers")
else()
    online_check_rust()
endif()

# With MSVC it must be asked for: nobody has checked that it simulates exactly as the server does
if(ONLINE_PROBLEM OR MSVC)
    set(ONLINE_DEFAULT OFF)
else()
    set(ONLINE_DEFAULT ON)
endif()
option(ONLINE "Build the online game. Needs Rust." ${ONLINE_DEFAULT})

if(ONLINE AND ONLINE_PROBLEM)
    message(FATAL_ERROR "ONLINE is enabled, but ${ONLINE_PROBLEM}")
elseif(ONLINE)
    message(STATUS "Online game: yes (${ONLINE_RUST_TARGETS})")
elseif(ONLINE_PROBLEM)
    message(STATUS "Online game: no, ${ONLINE_PROBLEM}")
else()
    message(STATUS "Online game: no")
endif()

# Adds the network library to the game, and compiles its simulation as the server does
function(online_setup target)
    set(directory "${CMAKE_BINARY_DIR}/online")
    set(cargo_directory "${directory}/target")
    set(build_id "${directory}/sim_build_id.h")

    set(environment "")
    if(APPLE AND CMAKE_OSX_DEPLOYMENT_TARGET)
        list(APPEND environment "MACOSX_DEPLOYMENT_TARGET=${CMAKE_OSX_DEPLOYMENT_TARGET}")
    endif()
    foreach(rust_target ${ONLINE_RUST_TARGETS})
        if(MINGW OR CMAKE_CROSSCOMPILING AND NOT APPLE)
            # its few C files, with the compiler of the game
            string(REPLACE "-" "_" name ${rust_target})
            list(APPEND environment "CC_${name}=${CMAKE_C_COMPILER}" "AR_${name}=${CMAKE_AR}")
        endif()
    endforeach()
    set(cargo ${CMAKE_COMMAND} -E env ${environment} "${CARGO_EXECUTABLE}")
    set(cargo_options --locked --profile client --target-dir "${cargo_directory}")

    set(libraries "")
    set(commands "")
    foreach(rust_target ${ONLINE_RUST_TARGETS})
        # With all the crate types of its manifest there would be no LTO, and a library of four times the size
        list(APPEND commands COMMAND ${cargo} rustc ${cargo_options} -p claudius-net --lib --crate-type staticlib
            --target ${rust_target})
        list(APPEND libraries "${cargo_directory}/${rust_target}/client/${CMAKE_STATIC_LIBRARY_PREFIX}claudius_net${CMAKE_STATIC_LIBRARY_SUFFIX}")
    endforeach()
    set(library ${libraries})
    list(LENGTH libraries count)
    if(count GREATER 1)
        # an application for several architectures
        set(library "${directory}/libclaudius_net.a")
        list(APPEND commands
            COMMAND lipo -create ${libraries} -output "${library}.new"
            COMMAND ${CMAKE_COMMAND} -E copy_if_different "${library}.new" "${library}")
    endif()

    # Always run: only cargo knows whether something changed. It touches nothing if not
    add_custom_target(online_library
        COMMAND ${cargo} run --quiet ${cargo_options} -p claudius-sim-id -- "${build_id}"
        ${commands}
        BYPRODUCTS "${build_id}" "${library}"
        WORKING_DIRECTORY "${PROJECT_SOURCE_DIR}/online"
        COMMENT "Network library of the online game"
        USES_TERMINAL
        VERBATIM
    )
    add_dependencies(${target} online_library)

    # Peers with another simulation cannot play together, so the game must know which one it has
    set(sim "${PROJECT_SOURCE_DIR}/src/online/sim.c")
    if(MSVC)
        set(include_flag "/FI\"${build_id}\"")
    else()
        set(include_flag "-include \"${build_id}\"")
    endif()
    set_property(SOURCE "${sim}" APPEND_STRING PROPERTY COMPILE_FLAGS " ${include_flag}")
    set_property(SOURCE "${sim}" APPEND PROPERTY OBJECT_DEPENDS "${build_id}")

    # Only one file has the number: the others do not have to be compiled again for each release
    set(updater "src/online/client/updater.c")
    set_property(SOURCE "${updater}" APPEND PROPERTY COMPILE_DEFINITIONS "CLAUDIUS_RELEASE=${ONLINE_RELEASE}")
    if(ONLINE_RELEASES_PAGE)
        set_property(SOURCE "${updater}" APPEND PROPERTY COMPILE_DEFINITIONS "CLAUDIUS_RELEASES_PAGE=\"${ONLINE_RELEASES_PAGE}\"")
    endif()

    target_compile_definitions(${target} PRIVATE CLAUDIUS_ONLINE)
    if(NOT MSVC)
        # The same as in online/crates/sim-sys/build.rs: the same expression must give the same result everywhere
        target_compile_options(${target} PRIVATE -ffp-contract=off -fsigned-char -fwrapv -fno-strict-aliasing)
        if(CMAKE_SIZEOF_VOID_P EQUAL 4 AND CMAKE_SYSTEM_PROCESSOR MATCHES "86|AMD64|amd64")
            # the old floating point unit rounds in its own way
            target_compile_options(${target} PRIVATE -msse2 -mfpmath=sse)
        endif()
    endif()

    # What "cargo rustc -p claudius-net --crate-type staticlib -- --print native-static-libs" asks for
    if(APPLE)
        set(system_libraries iconv "-framework Security" "-framework CoreFoundation")
    elseif(WIN32)
        set(system_libraries bcrypt advapi32 kernel32 ntdll userenv ws2_32 dbghelp)
    else()
        set(system_libraries pthread dl m gcc_s)
    endif()
    target_link_libraries(${target} "${library}" ${system_libraries})
endfunction()

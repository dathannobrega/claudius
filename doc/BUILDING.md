# Building Julius

To build Julius, you need:

- a compiler
- `cmake`
- `SDL2`
- `SDL2_mixer`
- `libpng` (optional, a bundled copy will be used if not found)

After downloading or cloning the sources, run the following commands:

	$ mkdir build && cd build
	$ cmake ..
	$ make

This results in a `julius` executable for your platform.

See [Running Julius (wiki)](https://github.com/bvschaik/julius/wiki/Running-Julius) for instructions on how to configure Julius.

See [Building Julius (Wiki)](https://github.com/bvschaik/julius/wiki/Building-Julius) for detailed build instructions and additional CMake flags.

## Online game

The online game needs Rust 1.90 or later (see [rustup.rs](https://rustup.rs)): `cmake` builds its network library,
`online/crates/net`, with `cargo`. It is included by default when Rust is found, only on desktop computers. Options:

- `-DONLINE=OFF`: without it, Rust is not needed. `-DONLINE=ON`: fail if it cannot be built. With MSVC it is off by
  default, because nobody has checked yet that the simulation is exactly the one of the server.
- `-DONLINE_RUST_TARGET=...`: the platform, if the guess is wrong. MinGW needs `rustup target add x86_64-pc-windows-gnu`.

With the online game, Windows 10 or later is needed.

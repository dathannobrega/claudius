# Building Claudius

You need:

- a C compiler and `cmake`
- `SDL2` and `SDL2_mixer`
- Rust 1.90 or later, for the online game
- `libpng` (optional, a bundled copy is used if it is not found)

With the submodules (`git clone --recursive`, or `git submodule update --init --recursive` afterwards):

```sh
cmake -S . -B build
cmake --build build -j
```

The program is `build/augustus`, and on macOS `build/augustus.app`: [IDENTITY.md](IDENTITY.md) says why it has that name. To start it
see [RUNNING.md](RUNNING.md).

## Online game

The online game needs Rust 1.90 or later (see [rustup.rs](https://rustup.rs)): `cmake` builds its network library,
`online/crates/net`, with `cargo`. It is included by default when Rust is found, only on desktop computers. Options:

- `-DONLINE=OFF`: without it, Rust is not needed. `-DONLINE=ON`: fail if it cannot be built. With MSVC it is off by
  default, because nobody has checked yet that the simulation is exactly the one of the server.
- `-DONLINE_RUST_TARGET=...`: the platform, if the guess is wrong. MinGW needs `rustup target add x86_64-pc-windows-gnu`.

With the online game, Windows 10 or later is needed.

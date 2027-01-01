# cfi - cat-for-images

A stateless utility and Rust library for drawing images directly in the terminal.

`cfi` writes **no** temp files, keeps no cache, and requires no configuration.

Protocols supported:
- Kitty
- Sixel (WIP)
- iTerm (WIP)

No external helper binaries for overlay windows.  
Low footprint only using `iamge` for decoding, `flate2` for zlib compression and Unix-only `rustix` for terminal size detection.


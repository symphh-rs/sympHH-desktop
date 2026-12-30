# Crates kept here

`gpui_platform_windows` is a copy of the crate of that name at 0.3.0, the
Windows backend of GPUI (github.com/zed-industries/gpui, Apache-2.0), as
published on crates.io. `Cargo.toml` names it under `[patch.crates-io]`, so
it is built in place of the published one.

It is here for one change: the scale the window is drawn at is multiplied by
the factor in `SYMPHH_INTERFACE_SCALE`, which `src/main.rs` sets from the
Interface size setting. Every line of ours is marked `// sympHH:`. The first
commit of this folder is the crate untouched, so `git log -p` on it shows
only what was changed.

When GPUI is upgraded: copy the new version of the crate over this one, put
the marked lines back, and check it for Windows:

    cargo check --target x86_64-pc-windows-msvc -p gpui_platform_windows

## The Symphonia crates

The changed copies of `symphonia-codec-aac`, the AAC decoder, and of
`symphonia`, the crate that lists the decoders, are kept in the
[engine's repository](https://github.com/symphh-rs/symphh-engine), and so is
`symphh-opus`, our Opus decoder. `Cargo.toml` takes the two copies from there;
the second brings the Opus decoder with it.

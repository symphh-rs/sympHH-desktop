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

## symphonia-codec-aac

A copy of the crate of that name at 0.5.5, the AAC decoder of Symphonia
(github.com/pdeljanov/Symphonia, MPL-2.0), as published on crates.io. rodio
decodes with it. `Cargo.toml` names it under `[patch.crates-io]`.

It is here for one change, in `src/aac/mod.rs`: the published decoder refuses
a song with more than two channels (as 0.6.1 still does), and this one plays
those with 3, 5 and 6 (3.0, 5.0 and 5.1), each channel written to its place
in the order FLAC and Vorbis have, which is what `src/channels.rs` goes by.
Still refused: four channels, which in AAC are left, right, centre and back
centre and which sympHH would take for four corners; and 7.1, which encoders
describe with a program config element that the decoder does not read. Every
line of ours is marked `// sympHH:`, and the first commit of this folder is
the crate untouched. The files stay under the MPL, as their headers say.

It is checked by the tests in `src/player.rs` named for AAC, on the short
songs in `src/testdata`, which come from two encoders (ffmpeg's and
Fraunhofer's) and in two wrappings (M4A and raw AAC).

When rodio moves to another Symphonia: see whether that decoder plays more
than two channels by itself. If it does, and in the same order, this folder
and its line in `Cargo.toml` can go; if not, copy the new version here and
put the marked lines back.

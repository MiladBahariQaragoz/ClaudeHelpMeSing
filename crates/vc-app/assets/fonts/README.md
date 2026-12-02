# Fonts

`Phosphor.ttf` is the regular weight of [Phosphor Icons](https://phosphoricons.com/) (MIT License,
Copyright (c) 2020 Phosphor Icons), as packaged by the
[egui-phosphor](https://github.com/amPerl/egui-phosphor) crate 0.14 (MIT OR Apache-2.0). The font
is vendored instead of depending on the crate because egui-phosphor 0.14 targets egui 0.36, and
the app uses egui 0.37. The codepoints in `src/icons.rs` are copied from that crate.

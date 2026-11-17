# Key icons

`material/` holds icons from Google's **Material Symbols** (outlined style, 24 px), downloaded from the official
repository https://github.com/google/material-design-icons (`symbols/web/<name>/materialsymbolsoutlined/<name>_24px.svg`).
They are licensed under the **Apache License 2.0**; the license text is in `LICENSE-APACHE-2.0.txt`.

The list of names is `scripts/icon-names.txt`. To add an icon, append its name there and run `scripts/fetch_icons.sh`.
The icons are embedded into the app at build time (see `crates/app/build.rs`), so nothing is shipped as loose files.

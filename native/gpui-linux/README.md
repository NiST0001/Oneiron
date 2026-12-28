# Pinned GPUI Linux platform source

Oneiron patches Apache-2.0 `gpui_platform_linux` 0.3.0 ([upstream source](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui_platform_linux), crate SHA-256 `661f1ddbc3dd778f083f4bdffc931dfc13ad02c6d4c1b6b434c4b85dbcf12f51`). See `LICENSE-APACHE` and `NOTICE`. The application and `gpui_platform` share this platform patch and the `gpui_renderer_wgpu` 0.3.0 patch.

## File inventory

- `Cargo.toml`: upstream normalized crate manifest with the Plasma protocol dependency removed. The authoritative lockfile is `../gpui/Cargo.lock`.
- `LICENSE-APACHE`: upstream license; the repository's archive inventory lists no upstream NOTICE for this crate. `NOTICE` records provenance and local modifications.
- `src/gpui_platform_linux.rs`, `src/linux.rs`, `src/linux/wayland.rs`: crate/module entry points, with Oneiron's Wayland clipboard API exported.
- `src/linux/wayland/{client.rs,clipboard.rs,clipboard/composer_offer.rs}`: scoped Ctrl+V and Ctrl+Shift+V capabilities, selection lifetime tracking, asynchronous offer-scoped transfer and URI parsing.
- `src/linux/platform.rs`: the asynchronous clipboard path also handles file-manager offers. Wayland publishes external file paths as URI lists and GNOME copied-files, preserves cut/copy in file-manager pastes, and establishes pointer modality on data-device entry.
- `src/linux/wayland/window.rs` and `client.rs`: shortcut remapping, `ext-background-effect-v1` blur, startup activation, park/wake/unmap, callback identity and the original shared GPU shutdown barrier. Frame signals use upstream receipt-time sampling.
- Remaining `src/`: upstream platform implementations, including X11/headless sources to preserve declared feature targets. No registry metadata, extra manifests, nested lockfile, build artifacts or copied dependencies.

## Transfer behavior

The focused Composer claims Ctrl+V. The focused terminal claims Ctrl+Shift+V for plain text only. Both use the same one-shot Wayland reader; held-key repeats have no read capability. The receive FD is nonblocking and the foreground task yields so the existing calloop `WaylandSource` can flush the request and dispatch clipboard events. A changed selection or keyboard leave closes the captured offer epoch and wakes pending reads, including a stalled receive FD. No clipboard polling, synchronous fallback or cache population is needed.

For rich Composer pastes the reader prefers GNOME/MATE copied-files or `text/uri-list` (local UTF-8 absolute file URIs), then `image/png` or JPEG-only `image/jpeg`, then one UTF-8 text target (CRLF normalized). Malformed lists are rejected as a unit; plain text never supplies file paths. Failed transfers can fall through on the same live offer. Encoded images go to the existing private import lane for validation; an image rejected by that lane does not trigger another read. `cut` is treated as a copy. The primary selection and legacy save-PNG action retain their own behavior.

# Pinned GPUI Windows platform source

Oneiron patches `gpui-pre-windows` 0.3.10 (Zed `08cbb88a152c3751a43e853425a70e9f631a5918`, upstream crate SHA-256 `80670f987b920fba019917b2e222ecf2b377f2a6d77872010c7d284c235837b3`). See `LICENSE-APACHE` and `NOTICE`. The application resolves `gpui-pre-wgpu` through the patch in `../gpui/Cargo.toml`.

- `src/platform.rs` retains the Win32 message loop and DWM frame clock. It shares one GPU context across windows and uses Cosmic Text with Segoe UI as the system fallback.
- `src/window.rs` loads both sizes of the Oneiron icon and uses one HWND/HINSTANCE pair for the WGPU surface, GPUI window handle and same-frame underlay. `startup_toplevel` exposes the original device and error state; `park()` hides the HWND and stops drawing while the application drains the device.
- `src/events.rs` queues the latest physical client size for the next draw, pauses presentation while minimized and releases the surface on `WM_DESTROY`. Native keyboard, IME, pointer, Direct Manipulation and clipboard handling remain in the Win32 platform.

WGPU tries hardware Vulkan, then DX12 if adapter, device or surface configuration fails. `ONEIRON_NATIVE_WINDOWS_BACKEND=vulkan` or `dx12` pins one API. Both use the same WGSL pipelines. The upstream standalone DirectX implementation, HLSL sources and shader build script are omitted. Windows builds and hardware validation use the application root `../gpui`.

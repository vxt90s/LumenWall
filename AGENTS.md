# LumenWall

Use Rust 2024 on Windows x64. Keep the wallpaper engine and tray in the daemon. Keep the studio in a separate process and use the shared named-pipe protocol for mutations. Closing Studio must leave the daemon alive.

Use local assets and Win32 APIs. Keep generated brand artwork reproducible and prevent invalid media or shader files from replacing the active wallpaper. Exercise playback and IPC through the shipped executables and measure performance before making resource-budget claims.

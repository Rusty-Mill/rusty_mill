---
category: Changed
changelog: rusty-mux-gui release builds on Windows open no console window; a fatal error with no terminal shows in a message box.
---
## 2026-12-02 - rusty-mux-gui opens no console on Windows

- **Changed:** a release build of `rusty-mux-gui` is a Windows GUI program. Started from a terminal it still prints there; started from a shortcut or Explorer it shows only fatal errors, in a message box. Desktop notifications and opening the config file no longer flash a console.
- **Known limitations:** a terminal does not wait for a direct launch. Started with no terminal, config and profile warnings are not shown. `rusty_term --gui` is still a console program.

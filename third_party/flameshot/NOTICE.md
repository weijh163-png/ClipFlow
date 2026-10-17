Flameshot v14.0.0 is distributed as a separate Windows program alongside 财务小秘书.

- Project and corresponding source: https://github.com/flameshot-org/flameshot/tree/v14.0.0
- Windows release: https://github.com/flameshot-org/flameshot/releases/tag/v14.0.0
- License: GPL-3.0-or-later (see LICENSE in this directory)
- Official portable archive SHA-256: `4dca8914d79e759902cc7d2621b6554636c62748d1ae7f554f15d9ddd3bb4632`

财务小秘书 launches the unmodified `flameshot.exe gui` as a separate process. It falls back to the Windows screenshot tool when Flameshot is unavailable. Flameshot's source is not copied into the Tauri application.

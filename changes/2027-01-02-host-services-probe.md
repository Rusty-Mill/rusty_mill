---
category: Added
changelog: A host services probe example for hand-checking native dialogs, clipboard and file drop.
---
## 2027-01-02 - Host services probe example

- **Added:** `rusty_render_host` example `dialogs` (features `softbuffer,dialogs,clipboard`): buttons for the native Open, Save and Yes/No dialogs, clipboard copy and paste, and a list of dropped files, each result shown in the window and logged to stderr. It exists so card #1863's native qualification (Dottius, PR #2740) has something to click. Nano authorized a hand run on Beast on 2027-01-02; the probe was built and launched there, and no check has been completed or recorded yet.
- **Known limitations:** an adapter reports cancel and a missing backend the same way; a quiet stderr does not show a backend exists. The probe prints file names only and never clipboard contents.

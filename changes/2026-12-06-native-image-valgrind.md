---
category: Changed
changelog: Prepare the native CI image to run the existing Valgrind lanes.
---
## Prepare the native image for Valgrind

- **Changed:** The image recipe includes the Ubuntu Valgrind package already used by two CI jobs. The offline smoke checks Valgrind and binutils before an image can be published. No live CI job switches in this PR.

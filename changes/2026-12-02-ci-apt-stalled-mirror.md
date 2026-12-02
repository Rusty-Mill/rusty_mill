---
category: Fixed
changelog: CI's native package install gives up on a stalled Ubuntu mirror after 20 s and retries, instead of timing out the job before it builds.
---
## 2026-12-02 - CI apt install no longer hangs on a stalled mirror

- **Fixed:** `setup-build-env`'s APT helper passes `Acquire::http::Timeout=20`, `Acquire::https::Timeout=20` and `Acquire::Retries=3` to every `apt-get` call. On the Ubuntu 26.04 image the mirror list names the regional EC2 mirror, which `prefer_ubuntu_archive.py` doesn't recognise, and its stalls ran `setup-build-env` past its timeout in two merge-queue runs for #2068 (runs 46803639647, 46806039280), before any build step.
- **Unchanged:** repositories, mirror priorities, signature settings, the download cache, and every job and required check.

# #1236: re-create dedup-manager with INTENT.md 0.1.1-stage1 (self-contained)

Paste everything below into Claude Code on BaileyAi. Nano approved the 0.1.1-stage1
text and the #1236 design on 2026-11-29 (D265 to D267 and D273), and chose to replace the root
commit (D266).

---

Card #1236 (Let Em Loose, M2) is approved. Replace the dedup-manager repo with one that
holds a single commit with INTENT.md 0.1.1-stage1. Push nothing anywhere. Run these
exactly, and stop and report if any check fails.

1. Write the new INTENT.md to a scratch file with this exact heredoc (quoted delimiter, no edits):

```bash
mkdir -p /tmp/lel-1236 && cat > /tmp/lel-1236/INTENT.md <<'INTENT_EOF'
id: dedup-manager
version: 0.1.1-stage1
goal: Find and safely reclaim exact duplicates, and the same image saved with different metadata, across local drives and NAS shares, with a GUI.
interface: one scanning engine; a desktop GUI, a local web UI and a scriptable command line over the same engine
platform: Windows first
toolchain: Rust, stable channel, one pinned version
command_line:
  - "the executable seam/run in the repo is the command line; it may build the app on first call"
  - "seam/run scan --state DIR ROOT... prints one JSON object: version 1 and groups, each with id, kind (bytes or image), files (path, size), keeper and keeper_reason"
  - "seam/run quarantine --state DIR --into Q --confirm ID... moves every copy except the keeper of each named group into Q; without --confirm nothing moves"
  - "seam/run purge --into Q --confirm empties Q"
  - "exit 0 on success, 2 when a request is refused (such as removing the last copy), anything else is a failure"
targets:
  first_full_scan: at most 30 minutes per TB on reference hardware (about 10 hours for 20 TB)
  incremental_rescan: under 1 hour after adding 50 GB
  crash_loss: at most a few minutes of scan work; relaunch resumes where it stopped
  ui_responsive_during_scan: true
  test_scale: a 500 GB synthetic tree shaped like Nano's drive, plus a read-only shadow run on a real subset
always:
  - nothing is moved or removed until Nano confirms; the app suggests which copy to keep and Nano approves, in bulk where possible
  - removed copies go to a quarantine Nano reviews and purges later
  - two match kinds: byte-identical, and the same image (identical pixels) with different or missing metadata
  - each group shows its match kind, and for same-image groups which copy has the richer metadata
  - NAS shares are scanned as mounted paths (mapped drives or UNC paths)
never:
  - lose the last copy of any file
  - change a file's contents in place
  - permanently delete anything without passing through quarantine
  - follow links outside the scanned roots
examples:
  - three identical 4 GB videos in three folders -> one group, a suggested keeper, nothing moves until confirmed
  - same name and size, different bytes -> not a duplicate
  - beach.jpg (full EXIF) and "copy (2).jpg" (same pixels, no metadata) -> one same-image group; suggests keeping beach.jpg because it has the metadata
  - the same files on drive D: and on a mapped NAS share -> one group across both
taste: pending
reversibility:
  irreversible: purging quarantine
  reversible: moving to quarantine
INTENT_EOF
sha256sum /tmp/lel-1236/INTENT.md; wc -c /tmp/lel-1236/INTENT.md
```
It must print sha256 `20928a7036f24e74e08a73fa8108ed582aed06e7382dfbc2dcda0a5101014bab` and 2555 bytes. Stop if not.

2. Check that the old repo is the one #1234 made and that nothing else has been added to it:
```bash
sudo -u orch-runner git -C /srv/lel/dedup-manager rev-parse HEAD
sudo -u orch-runner git -C /srv/lel/dedup-manager status --porcelain
sudo -u orch-runner git -C /srv/lel/dedup-manager rev-list --all --count
```
HEAD must be `c0c83a95daf2e1807ffc70999eed2230a4aad863`, status must be empty and the count must be 1. If anything differs, stop and report: someone has used the repo since.

3. Move the old repo out of the way rather than deleting it. Nano can remove the backup later:
```bash
sudo install -d -o orch-runner -g orch-runner -m 0700 /srv/lel/.retired
sudo mv /srv/lel/dedup-manager /srv/lel/.retired/dedup-manager-v0.1-stage1
```

4. Create the new repo, owned by `orch-runner`:
```bash
sudo install -d -o orch-runner -g orch-runner -m 0755 /srv/lel/dedup-manager
sudo -u orch-runner git -C /srv/lel/dedup-manager init -b main
sudo install -o orch-runner -g orch-runner -m 0644 /tmp/lel-1236/INTENT.md /srv/lel/dedup-manager/INTENT.md
sudo -u orch-runner git -C /srv/lel/dedup-manager add INTENT.md
sudo -u orch-runner git -C /srv/lel/dedup-manager -c user.name="Nano" -c user.email="nano@localhost" commit -m "Add INTENT.md 0.1.1-stage1 (approved 2026-11-29, card #1236)"
```
Do not touch `/srv/lel/experiment`. Add nothing else.

5. If SELinux is enforcing (`getenforce`), match the label of `/srv/lel/toy/repo`: `sudo chcon -R --reference=/srv/lel/toy/repo /srv/lel/dedup-manager`.

6. Report these outputs:
```bash
sudo -u orch-runner git -C /srv/lel/dedup-manager ls-tree -r HEAD
sudo -u orch-runner git -C /srv/lel/dedup-manager rev-parse HEAD
sudo -u orch-runner git -C /srv/lel/dedup-manager rev-list --all --count
sudo -u orch-runner sha256sum /srv/lel/dedup-manager/INTENT.md
ls -ld /srv/lel/.retired/dedup-manager-v0.1-stage1
```
The tree must hold exactly one file, INTENT.md, with the hash from step 1, and the count must be 1.

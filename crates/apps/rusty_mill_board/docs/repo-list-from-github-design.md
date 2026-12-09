# Design: the repo list comes from GitHub (card #1716)

- **Status:** Answered by Nano 2026-12-07 (section 8); slices 1 to 4 built in PR #2202 (section 9). Not deployed.
- **Scope:** `rusty_mill_board` (`github.rs`, `projects.rs`, `settings.rs`, `syncer.rs`).
- **Builds on:** `repos-and-agent-permissions-design.md` (repos as their own entity, `RepoInfo.github`), #2144 (repo settings, default repo, slug).
- **Decision behind it:** Nano, voice, 2026-12-07 (remind-me `mem_1a9e80529bb54907a323746f1a7cfb03`): GitHub owns which repos exist; Mill Board owns projects, their status and the repo each maps to.

## 1. Today

`projects.json` holds `repos: {name -> RepoInfo{github?}}` and projects with edges to repos. Repos are typed in Settings, or arrive through `settings_projects_set`. `GithubConfig` is one `owner/name` plus one token, used by the card-to-issue sync and the merge watch (`syncer.rs`, 300 s merge-watch cadence). Nothing lists repos from GitHub.

## 2. Shape: a port, a snapshot, a flag overlay

Keep the registry the owner of projects. Add one new fact set, **observed**, that GitHub owns and the board only caches.

```rust
/// What GitHub says about one repository. Read-only; never typed in.
struct Observed { slug: String /* owner/name */, id: u64, default_branch: String,
                  archived: bool, private: bool }

/// Port. The GitHub adapter implements it; tests use a fake.
trait RepoSource { fn list(&self, owners: &[Owner]) -> Result<Vec<Observed>, SourceError>; }
```

- Adapter: `GET /users/{o}/repos` (or `/user/repos?affiliation=owner`, private ones included, only when `GET /user` says the token is `{o}`'s own) or `/orgs/{o}/repos`, `type=all`, `per_page=100`, paged, in `github.rs` beside `GithubMerged`; same blocking `Http`, same redacted-token rule. Names validated with `plain()` at the boundary; any unexpected shape is a `SourceError`, never a partial list.
- **Identity is the numeric GitHub repo id**, not the slug. A rename or transfer keeps the id, so it updates the slug and never looks like "vanished plus new".
- Snapshot file `repos-observed.json` (next to `projects.json`): `{fetched_ms, ok, owners, repos:[Observed + first_seen_ms, last_seen_ms]}`. One writer (the refresher), atomic replace. Not in the card store, not in tick.
- Pure function `reconcile(registry, snapshot) -> Vec<RepoState>` where `RepoState` is one of `Linked`, `Unassigned` (on GitHub, no project), `Archived`, `Missing` (in registry with a slug, not on GitHub), `Renamed{from,to}`, `Stale` (last refresh failed). Domain logic stays free of I/O; everything above is unit-testable.

## 3. Behaviour

| Event | Result |
|---|---|
| New repo on GitHub | Listed as `unassigned`. No project is created (out of scope per card). |
| Rename / transfer | Same id: registry slug updated to the new one, a note on its projects ("renamed a -> b"). Cards untouched. |
| Archived on GitHub | Flag `archived` on the repo and on each project that maps to it. Not removed, status unchanged. |
| Deleted / no longer visible | Flag `missing` on its projects. Never dropped; cleared by an admin (`settings_repo_set`), which is a registry write, not a GitHub one. |
| GitHub down / 401 / rate limit | Keep the last good snapshot, mark `stale` with the error class and age. No partial overwrite. |
| Hand-typed repo | Existing repos keep working. Their slug is matched to the snapshot on first refresh; no match gets `missing`, so the dry run shows the damage before anyone acts. |

"Nothing is hand-typed" is met by removing the way to add a *new* repo without a GitHub match: `settings_repo_add` takes an observed slug (picker), not free text. The legacy free-text path stays only for repos with no slug (not on GitHub), until Nano says to retire it.

## 4. Slices (each its own PR, each green alone)

1. **Port + snapshot + reconcile.** Pure code and fake-source tests; adapter with a recorded-response test; read-only `board_repos` MCP/API view and a Settings > Repositories panel showing state badges. Behind a flag, off by default.
2. **Refresher.** Thread in `syncer.rs` style (start/stop/restart on settings change), interval from settings, plus `settings_repos_refresh` on demand. Stale handling.
3. **Flags on projects.** `archived` / `missing` / `renamed` shown in `board_projects`, roadmap and the card dialog header. Rename updates the slug.
4. **Picker for adding repos** and the duplicate-spelling report (section 5).

Tests (acceptance 5): list matches GitHub after refresh; rename keeps id and updates slug; archived flagged not dropped; vanished flagged not dropped; GitHub unavailable keeps last good and marks stale; a token never appears in logs, errors or `Debug`.

## 5. Registry cleanup folded in (comment on #1716)

`portfolio-intelligence` (paused, no cards) beside `portfolio_intelligence`; `converge-continuum` (1 shipped) beside `converge_continuum`. Detector: normalise a name by lowercasing and mapping `-`, `.`, spaces to `_`; two names with one normal form are a *duplicate spelling group*. Output is a dry-run report only: per group, which spelling holds the cards (open, done, archived), status, repo edges, and which spelling is canonical (the one with cards, else the underscore one). A merge is a separate admin operation that moves cards with `card_assign`, removes the empty spelling from the registry and status file, and records the change in settings history. It runs only with Nano's go on the dry run, as with the tick migration. Slice 4, and it does not depend on GitHub.

## 6. Relation to Portfolio Intelligence

PI's discovery is repo and project inventory, derived and rebuildable. Per Nano's 2026-12-07 decision (`mem_f42e41ce598c42b3bc6153741a8a63ea`), PI takes its repo and project list from Mill Board and keeps no discovery list of its own. This card supplies exactly the plain list (slug, id, default branch, archived, visibility) and nothing analytical, so there is one discoverer. PI reads it through `board_repos` / `board_projects`.

## 7. Security

Read-only: a fine-grained token with *Metadata: read* only (a classic token needs `repo` to see private repos, which grants write; see question 2). Stored where `settings_github_set` already keeps the sync token; `has_token` only is ever returned; `Debug` redacts. No GitHub writes anywhere in this feature. A stored token is sent only to the host it was saved for: a save that moves the API base to another scheme, host or port without the token is refused, here and in `settings_github_set` (the token is required, so dropping it would leave nothing to save).

## 8. Open questions for Nano

1. Which owners and orgs does the list cover? (Default: `rusty-mill` plus the user `baileyrd`.)
2. ~~Token~~ **Decided (Nano, 2026-12-07, decision card): a separate read-only token.**
3. Refresh interval. (Recommended: hourly, plus on demand.)
4. Do private repos appear, and do archived repos show by default or behind a filter?
5. Retire free-text repo entry now, or keep it for non-GitHub repos?
6. Duplicate spellings: approve the detector and dry-run-only first step?

## 9. As built (PR #2202)

Differences from the plan above, each on purpose:

- **Rename is flagged, not written.** A rename is told by GitHub id, and each repository keeps its `former` slugs across refreshes, so it is still flagged after the next read. The registry slug is not rewritten by a background thread: the flag shows the new slug and an admin applies it with `settings_repo_set`. GitHub owns the fact; the registry changes only by a person's call.
- **Free-text entry.** Once a list has been read, `settings_repo_set` refuses a slug GitHub does not list for the configured owners. A repository *name* in the registry is still a board name, and repositories with no slug (not on GitHub) are untouched. A picker is not built: the Settings field stays text, validated on save.
- **Where it lives.** `repos.json` (owners, interval, token; owner-only) and `repos-observed.json` (the last list, with `stale`). `Board` holds the list in memory; `repo_states()` reconciles it with the registry on every read, so a registry edit shows at once.
- **Surfaces.** `settings_repos_set` (HTTP only: it carries the token), `settings_repos_clear`, `settings_repos_refresh` (also an MCP tool); `settings_get.repo_list`; `board_projects.repo_flags`; `board_project_spellings` (dry run); a "From GitHub" box under Settings > Repositories.
- **Duplicate spellings.** `board_project_spellings` reports groups with their cards (open, done, archived), status and repositories, and a canonical pick. The merge itself is not built: it waits for Nano's go on a real dry run.
- **Not done:** the repo flags are not yet drawn on the board, roadmap or card dialog; they are in `board_projects` and the Settings panel.

Spelling merge, decided 2026-12-09 (Nano, decision card): no merge operation. The live dry run found two groups, and in both the hyphen name is a repository's own project (the repositories are named `converge-continuum` and `portfolio-intelligence`), which cannot be removed. They are cleaned up by hand: move the one archived card with `card_assign`, and return the empty one to `active`. The report marks such names with `repo_project`.

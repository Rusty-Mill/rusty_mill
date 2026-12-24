"""Small, runner-independent helpers for CI's specialized-job selection.

The workflow already delegates Cargo dependency impact to affected_crates.py.
This module covers path-only front ends and package-specific checks while
making the selection contract unit-testable.
"""

from __future__ import annotations

import argparse
import io
import json
import re
import subprocess
import sys
import zipfile
from collections.abc import Callable, Iterable, Iterator


PATH_JOB_PREFIXES = {
    "dashboard": "crates/apps/rusty_meshed/data-mesh-monitor/",
    "term_web": "crates/libs/ui/rusty_term/web/",
    "key_desktop": "crates/apps/rusty_key/desktop/",
    # Standalone Tauri workspace, outside the root package graph: path-triggered here, and by the
    # ai_env_* packages below, which it path-depends on.
    "ai_env_gui": "crates/apps/ai_env_manager/gui/",
    "fair_play": "crates/apps/rusty_fair_play/",
    "agui": "crates/libs/protocol/rusty_agui/",
    # The viewer's smoke test renders this fixture; Cargo impact alone would miss a change to it.
    "rleval_viewer": "crates/apps/rocket_league/rleval/assets/replays/",
    # The rleval Python service (FastAPI + SQLModel) has no Cargo package to follow.
    "rleval_service": "crates/apps/rocket_league/rleval/service/",
    # The service image (and its Dockerfile.dockerignore): a release build, so only when it changes.
    "rleval_image": "crates/apps/rocket_league/rleval/Dockerfile",
    # The two-NAT harness itself: no Cargo edge reaches a shell script.
    "mesh_nat": "crates/apps/rusty_tailscale/interop/two_nat_test.sh",
    # The UI SDK out-of-tree consumer (card #1861) is its own workspace pinned to a libs tag:
    # no Cargo edge reaches it, so only a change under it selects its job.
    "ui_consumer": "crates/libs/ui/rusty_render/consumer/",
}

# What the rleval image copies in besides the Dockerfile (PATH_JOB_PREFIXES["rleval_image"]).
RLEVAL_IMAGE_INPUTS = tuple(
    "crates/apps/rocket_league/rleval/" + path
    for path in (
        "docker-compose.yml",
        "service/app/",
        "service/migrations/",
        "service/pyproject.toml",
        "service/alembic.ini",
    )
)

PACKAGE_JOB_PREFIXES = {
    "dashboard": ("rusty-meshed-",),
    "key_desktop": ("rk-",),
    "ai_env_gui": ("ai_env_",),
}

PACKAGE_JOB_NAMES = {
    "term_web": frozenset({"rusty_term"}),
    # The throughput floor (bench_vt_throughput) guards the engine in
    # rusty_term_core and the binary that drives it in rusty_term.
    "term_bench": frozenset({"rusty_term_core", "rusty_term"}),
    "fair_play": frozenset({"rusty_fair_play"}),
    "agui": frozenset({"rusty_agui"}),
    "win32": frozenset({"rusty_win32"}),
    "multimodal_db": frozenset({"rusty_multimodal_db"}),
    "rleval_viewer": frozenset({"replay-viewer"}),
    # RB-SIM-001: the simulator's determinism gate. The harness binary lives in rb_verify_cli, so a
    # change to any crate the sim runs through (or the harness) selects it.
    "rb_determinism": frozenset(
        {"rb_domain", "rb_physics_bullet", "rb_env", "rb_rlbot_core", "rb_verify_cli"}
    ),
    "rleval_app": frozenset({"rleval-app"}),
    "rusty_config_no_std": frozenset({"rusty_config"}),
    "tls_engine": frozenset({"rusty_tls"}),
    # The constant-time evidence for the native crypto crates (valgrind taint
    # runs and pinned disassembly budgets). Selected when any of them, or a
    # dependency that makes one of them affected, changes.
    "crypto_ct": frozenset(
        {"rusty_ct_check", "rusty_sha2", "rusty_pk", "rusty_aead", "rusty_crypto_key"}
    ),
    # rusty_rand's per-OS backends that no other job compiles: the Linux targets
    # the default runner is not (aarch64, and riscv64 for the /dev/random path).
    "rand_platforms": frozenset({"rusty_rand"}),
    # The mesh hub's direct-path test (two Linux NATs). Reverse dependents of
    # ts-engine, ts-magicsock, ts-derp, ts-control and ts-dial all end in one of these.
    "mesh_nat": frozenset({"ts-net", "ts-hub", "ts-daemon"}),
    # The web client core builds for wasm32 (C15, D440); no other job targets it.
    # The job also runs the browser-against-server test (C15 W5), so a change to
    # the server it runs against selects it too.
    "mux_web": frozenset({"rusty_mux_web", "rusty_mux_server"}),
    # The Mill Board browser host builds for wasm32 (card #1834); no other job targets it.
    "board_web": frozenset({"rusty_board_web", "rusty_board_web_gpu"}),
    # rusty_render's tests, goldens included, run on wasm32-wasip1 under Node: the
    # fingerprints must match native bit for bit (card #1841). No other job does.
    "render_wasm": frozenset({"rusty_render", "rusty_ui"}),
    # The glass frame budget (card #1844): the wgpu backend's counted cost per fixed scene,
    # compared with the base. Selected when the backend is affected (its own change or a dependency's).
    "render_budget": frozenset({"rusty_render_wgpu"}),
}

SPECIALIZED_JOB_NAMES = tuple(
    dict.fromkeys((*PATH_JOB_PREFIXES, *PACKAGE_JOB_NAMES))
)


def full_plan_outputs() -> dict[str, str]:
    """Return the complete output set for every conservative full fallback."""
    return {
        "full": "true",
        "packages": "",
        "ci_only": "false",
        **{job: "true" for job in SPECIALIZED_JOB_NAMES},
        "msrv_manifests": "",
        "shards": "[1,2,3]",
        "components": '[{"component":"workspace","packages":"","native":"true"}]',
    }


def ci_smoke_plan_outputs(changed_paths: Iterable[str] = ()) -> dict[str, str]:
    """Return CI-only smoke outputs, retaining checks selected by CI paths."""
    return {
        "full": "false",
        "packages": "",
        "ci_only": "true",
        **{job: str(enabled).lower() for job, enabled in specialized_job_flags(changed_paths, ()).items()},
        "msrv_manifests": "",
        "shards": "[1]",
        "components": '[]',
    }


def event_plan(
    event: str, pr_base: str = "", push_before: str = "", merge_base: str = ""
) -> tuple[str, str]:
    """Return ``(mode, base)`` before Git history is fetched and verified."""
    if event == "workflow_dispatch":
        return "full", ""
    if event == "merge_group":
        # The queue's temporary branch is the base commit plus the queued PRs;
        # the diff from that base is exactly what this entry would merge.
        return ("scoped", merge_base) if merge_base else ("full", "")
    if event == "pull_request":
        return ("scoped", pr_base) if pr_base else ("full", "")
    if event == "push":
        if not push_before or push_before == "0" * 40:
            return "full", ""
        return "scoped", push_before
    return "full", ""


def pr_checkout_base(
    ref: str, merge_sha: str, pr_head: str, event_base: str, cwd: str | None = None
) -> str:
    """Prove the synthetic PR merge's first parent before narrowing its diff.

    The event's base can be older than the merge checkout after main advances.
    Do not use the first parent of a plain head checkout, a mismatched merge,
    or a merge from a diverged base history.
    """
    if not re.fullmatch(r"refs/pull/[1-9][0-9]*/merge", ref):
        return ""
    if not all(re.fullmatch(r"[0-9a-f]{40}", sha) for sha in (merge_sha, pr_head, event_base)):
        return ""
    result = subprocess.run(
        ["git", "rev-list", "--parents", "-n", "1", "HEAD"],
        check=False,
        capture_output=True,
        text=True,
        cwd=cwd,
    )
    parts = result.stdout.split()
    if result.returncode or len(parts) != 3 or parts[0] != merge_sha or parts[2] != pr_head:
        return ""
    base = parts[1]
    return base if base_is_ancestor(event_base, base, cwd=cwd) else ""


# The artifact a pull-request run leaves behind so the merge queue can tell
# whether that run already tested the exact commit the queue would merge.
TESTED_RECORD_ARTIFACT = "tested-tree"
TESTED_RECORD_FILE = "tested-tree.txt"


def platform_outputs(event: str, linux_tested: bool = False) -> dict[str, str]:
    """Return the runner platforms this event's run covers.

    A pull request runs on Linux only. The merge queue runs Windows, and Linux
    too unless ``linux_tested``: a green pull-request run already
    tested the queue entry's exact tree on the same first parent. Every other
    event (manual, scheduled) runs both. There is no macOS leg: the project does
    not run CI on macOS, and a macOS job only waits for a runner that never comes.
    Each tree is therefore tested once
    per platform before it merges.

    Clippy is the exception: a pull request also lints on Windows, because
    Windows-only lints were the most common reason a queue entry was ejected.
    """
    linux = event != "merge_group" or not linux_tested
    others = event != "pull_request"
    rust_os = [os for os, on in (("ubuntu-latest", linux), ("windows-latest", others)) if on]
    clippy_os = [os for os, on in (("ubuntu-latest", linux), ("windows-latest", True)) if on]
    # Never empty (an empty matrix is an error); the job itself is skipped when Linux is.
    rand_os = ["ubuntu-latest"]
    return {
        "linux": str(linux).lower(),
        "windows": str(others).lower(),
        "rust_os": json.dumps(rust_os, separators=(",", ":")),
        "clippy_os": json.dumps(clippy_os, separators=(",", ":")),
        "rand_os": json.dumps(rand_os, separators=(",", ":")),
    }


def tested_record(head: str = "HEAD", cwd: str | None = None) -> str:
    """Identify what a run tests: the commit's tree and its first parent."""
    result = subprocess.run(
        ["git", "rev-parse", f"{head}^{{tree}}", f"{head}^1"],
        check=True,
        capture_output=True,
        text=True,
        cwd=cwd,
    )
    return " ".join(result.stdout.split())


def tested_checkout(cwd: str | None = None) -> dict[str, object]:
    """Capture a clean actual checkout for an inert per-job provenance receipt.

    Call at the work boundary, before writing receipt files outside the checkout.
    This is separate from the legacy two-field Linux reuse record. No workflow
    invokes this helper. Authentication of the job/work boundary is external.
    """
    dirty = subprocess.run(
        ["git", "status", "--porcelain", "--untracked-files=all"],
        check=True, capture_output=True, text=True, cwd=cwd,
    ).stdout
    if dirty:
        raise ValueError("tested_checkout_dirty")
    result = subprocess.run(
        ["git", "show", "-s", "--format=%H %T %P", "HEAD"],
        check=True, capture_output=True, text=True, cwd=cwd,
    ).stdout.split()
    if len(result) != 4 or not all(re.fullmatch(r"[0-9a-f]{40}", v) for v in result):
        raise ValueError("tested_checkout_two_ordered_parents_required")
    return dict(commit=result[0], tree=result[1], parents=result[2:])


def required_job_keys(workflow: str) -> list[str]:
    """Read ci.yml's existing gate dependency keys without evaluating its jobs.

    Evidence producers/verifiers must read the workflow from the tested tree.
    Only a complete literal multiline list is supported. Validate every item
    through the next sibling property or job end, including any unsupported
    suffix. Unknown syntax fails closed; this does not change workflow planning.
    """
    gates = re.findall(r"(?ms)^  required-gate:\n(.*?)(?=^  [a-zA-Z0-9_-]+:|\Z)", workflow)
    if len(gates) != 1:
        raise ValueError("required_job_keys_unavailable")
    # Capture the complete value through the next sibling property or job end.
    # Matching a run of valid items alone could silently certify just a prefix.
    declarations = re.findall(
        r"(?ms)^    needs:([^\n]*)(?:\n|\Z)(.*?)(?=^    [a-zA-Z0-9_-]+:|\Z)", gates[0]
    )
    if len(declarations) != 1 or declarations[0][0]:
        raise ValueError("required_job_keys_unavailable")
    keys: list[str] = []
    for line in declarations[0][1].splitlines():
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        match = re.fullmatch(r"      - ([a-zA-Z0-9_-]+)", line)
        if match is None:
            raise ValueError("required_job_keys_unavailable")
        keys.append(match[1])
    if not keys:
        raise ValueError("required_job_keys_unavailable")
    if len(keys) != len(set(keys)):
        raise ValueError("required_job_keys_duplicate")
    return keys


def queued_pr_head(cwd: str | None = None) -> str:
    """Return the PR head a merge-queue commit merges (its second parent)."""
    result = subprocess.run(
        ["git", "rev-parse", "HEAD^2"], check=True, capture_output=True, text=True, cwd=cwd
    )
    return result.stdout.strip()


def _gh(args: list[str]) -> bytes:
    return subprocess.run(["gh", *args], check=True, capture_output=True).stdout


def _uploaded_records(repo: str, run_id: int, gh: Callable[[list[str]], bytes]) -> Iterator[str]:
    """Yield the tested-tree records a pull-request run uploaded."""
    listing = gh(["api", f"repos/{repo}/actions/runs/{run_id}/artifacts?name={TESTED_RECORD_ARTIFACT}"])
    for artifact in json.loads(listing)["artifacts"]:
        if artifact.get("expired"):
            continue
        blob = gh(["api", f"repos/{repo}/actions/artifacts/{artifact['id']}/zip"])
        with zipfile.ZipFile(io.BytesIO(blob)) as archive:
            yield archive.read(TESTED_RECORD_FILE).decode().strip()


def linux_already_tested(
    repo: str, gh: Callable[[list[str]], bytes] = _gh, cwd: str | None = None
) -> bool:
    """Whether a green pull-request run already tested this queue entry on Linux.

    A queue entry's commit merges the PR head (second parent) onto its first
    parent. A pull-request run of that head whose recorded tree and first
    parent are identical tested the same commit content, and the workflow is
    part of that tree, so repeating its Linux jobs adds nothing. Any lookup
    failure means "not tested".
    """
    try:
        record = tested_record(cwd=cwd)
        query = f"event=pull_request&status=success&head_sha={queued_pr_head(cwd=cwd)}"
        runs = json.loads(gh(["api", f"repos/{repo}/actions/workflows/ci.yml/runs?{query}"]))["workflow_runs"]
        for run in runs:
            if record in _uploaded_records(repo, run["id"], gh):
                print(f"Linux already tested by pull-request run {run['id']}", file=sys.stderr)
                return True
    except (subprocess.CalledProcessError, KeyError, ValueError, zipfile.BadZipFile) as error:
        print(f"Linux not reused: {error}", file=sys.stderr)
    return False


def changed_paths_from_git(base: str, head: str = "HEAD", cwd: str | None = None) -> list[str]:
    """Return every path changed across an event's base-to-head range.

    Disabling rename detection preserves both sides of a rename so moving an
    app file cannot accidentally skip checks owned by its former location.
    """
    result = subprocess.run(
        ["git", "diff", "--name-only", "--no-renames", base, head],
        check=True,
        capture_output=True,
        text=True,
        cwd=cwd,
    )
    return [line for line in result.stdout.splitlines() if line]


def base_is_ancestor(base: str, head: str = "HEAD", cwd: str | None = None) -> bool:
    """Whether a fetched event base actually belongs to the checked-out history."""
    return (
        subprocess.run(
            ["git", "merge-base", "--is-ancestor", base, head],
            check=False,
            capture_output=True,
            cwd=cwd,
        ).returncode
        == 0
    )


def is_workspace_wide_change(changed_paths: Iterable[str]) -> bool:
    """Whether a path can alter CI behavior for every workspace package."""
    return any(
        path == "rust-toolchain"
        or path == "rust-toolchain.toml"
        or path.startswith(".cargo/")
        or (path.startswith(".config/") and path != ".config/nextest.toml")
        for path in changed_paths
    )


def is_ci_path(path: str) -> bool:
    """Whether a path is CI implementation/configuration itself."""
    return (
        path == ".config/nextest.toml"
        or path.startswith(".github/workflows/")
        or path.startswith(".github/actions/")
        or path.startswith(".github/scripts/")
    )


def is_ci_only_change(changed_paths: Iterable[str]) -> bool:
    """Whether every changed file is CI implementation/configuration itself."""
    paths = tuple(changed_paths)
    return bool(paths) and all(is_ci_path(path) for path in paths)


def needs_ci_smoke(changed_paths: Iterable[str], packages: Iterable[str]) -> bool:
    """Whether a CI edit would otherwise run on no Cargo job at all.

    A change that also touches non-CI paths (every PR's change fragment, prose)
    is not CI-only, yet with no affected crate it selects no build lane. An
    affected crate's lanes already run the shared build setup, so they suffice.
    """
    return not any(packages) and any(is_ci_path(path) for path in changed_paths)


def specialized_job_flags(
    changed_paths: Iterable[str], packages: Iterable[str]
) -> dict[str, bool]:
    """Return all specialized CI jobs required by paths and Cargo impact.

    ``packages`` is the transitive reverse-dependent set selected by
    affected_crates.py.  This means a shared crate such as rusty_serve enables
    every app that actually depends on it, without guessing a one-to-one owner.
    """
    paths = tuple(changed_paths)
    package_set = set(packages)
    flags = {
        job: any(path.startswith(prefix) for path in paths)
        for job, prefix in PATH_JOB_PREFIXES.items()
    }
    for job, matching_packages in PACKAGE_JOB_NAMES.items():
        flags[job] = flags.get(job, False) or bool(package_set & matching_packages)
    # Exercise the compile-only Windows job when its workflow or planner changes,
    # including CI-only PRs with no affected Cargo package.
    flags["win32"] |= any(
        path in {
            ".github/workflows/ci.yml",
            ".github/scripts/ci_plan.py",
            ".github/scripts/test_ci_workflow.py",
        }
        for path in paths
    )
    # The frame budget runs when its own workflow steps or scripts change, even with no affected crate.
    flags["render_budget"] |= any(
        path in {
            ".github/workflows/ci.yml",
            ".github/scripts/ci_plan.py",
            ".github/scripts/render_budget.py",
            ".github/scripts/test_render_budget.py",
        }
        for path in paths
    )
    # Exercise the platform commands when their workflow or selection logic
    # changes, even when Cargo reports no affected crates (including CI-only).
    flags["rand_platforms"] |= any(
        path in {
            ".github/workflows/ci.yml",
            ".github/scripts/ci_plan.py",
            ".github/scripts/affected_crates.py",
            ".github/scripts/test_ci_workflow.py",
        }
        for path in paths
    )
    # The UI SDK consumer steps live in ci.yml and are selected here, so an edit to either file runs
    # them too (a skipped step reports success).
    flags["ui_consumer"] |= any(
        path in {".github/workflows/ci.yml", ".github/scripts/ci_plan.py"} for path in paths
    )
    # The two-NAT job runs a shell script and namespaces no other job touches,
    # so an edit to the workflow or the planner runs it too (a skipped job
    # reports success).
    flags["mesh_nat"] |= any(
        path in {".github/workflows/ci.yml", ".github/scripts/ci_plan.py"} for path in paths
    )
    # The native TLS engine's jobs are compiled only under a cfg no other job
    # sets, so an edit to the workflow or to the scripts they run would
    # otherwise never be exercised by the PR that makes it (a skipped job
    # reports success).
    flags["tls_engine"] |= any(
        path in {
            ".github/workflows/ci.yml",
            ".github/scripts/ci_plan.py",
            ".github/scripts/tls_fuzz_smoke.sh",
            ".github/scripts/live_internet_check.sh",
            ".github/scripts/limbo_differential.sh",
        }
        for path in paths
    )
    # The rleval service jobs run a pip install and a docker build that no Cargo edge reaches, so
    # an edit to the workflow or the planner runs them too (a skipped job reports success). The
    # image also installs the service's app, migrations and package metadata (with the
    # production extras, on its own Python), so those inputs and compose rebuild it as well.
    rleval_ci = any(path in {".github/workflows/ci.yml", ".github/scripts/ci_plan.py"} for path in paths)
    flags["rleval_service"] |= rleval_ci
    flags["rleval_image"] |= rleval_ci or any(path.startswith(RLEVAL_IMAGE_INPUTS) for path in paths)
    for job, prefixes in PACKAGE_JOB_PREFIXES.items():
        flags[job] = flags.get(job, False) or any(
            package.startswith(prefix) for package in package_set for prefix in prefixes
        )
    return flags


def member_manifests(changed_paths: Iterable[str]) -> str:
    """Space-separated changed crate manifests: the scope of msrv-compile on a scoped run.

    A crate's floor moves with its own manifest (rust-version, a new or optional
    dependency); the workspace root's manifest declares no crate. A code-only or
    lockfile-only change is left to the scheduled full sweep.
    """
    return " ".join(sorted({path for path in changed_paths if path.endswith("/Cargo.toml")}))


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--packages",
        default="",
        help="Space-separated affected workspace package names.",
    )
    parser.add_argument("--emit-full", action="store_true")
    parser.add_argument("--emit-ci-smoke", action="store_true")
    parser.add_argument("--event")
    parser.add_argument("--pr-base", default="")
    parser.add_argument("--pr-head", default="")
    parser.add_argument("--checkout-ref", default="")
    parser.add_argument("--checkout-sha", default="")
    parser.add_argument("--push-before", default="")
    parser.add_argument("--merge-base", default="")
    parser.add_argument("--verify-base")
    parser.add_argument(
        "--changed-from",
        help="Git commit from which to select changed paths through HEAD.",
    )
    parser.add_argument(
        "--requires-full",
        action="store_true",
        help="Exit successfully only if stdin contains a workspace-wide path.",
    )
    parser.add_argument("--is-ci-only", action="store_true")
    parser.add_argument(
        "--needs-ci-smoke",
        action="store_true",
        help="Exit successfully only if stdin edits CI and --packages is empty.",
    )
    parser.add_argument("--tested-record", action="store_true")
    parser.add_argument("--emit-platforms", metavar="EVENT")
    parser.add_argument("--repo", default="", help="owner/name, for the merge queue's reuse lookup.")
    args = parser.parse_args()
    if args.tested_record:
        print(tested_record())
        return
    if args.emit_platforms:
        tested = args.emit_platforms == "merge_group" and bool(args.repo) and linux_already_tested(args.repo)
        for key, value in platform_outputs(args.emit_platforms, tested).items():
            print(f"{key}={value}")
        return
    if args.emit_full:
        for key, value in full_plan_outputs().items():
            print(f"{key}={value}")
        return
    if args.emit_ci_smoke:
        paths = [line.strip() for line in sys.stdin if line.strip()]
        for key, value in ci_smoke_plan_outputs(paths).items():
            print(f"{key}={value}")
        return
    if args.event:
        pr_base = (
            pr_checkout_base(args.checkout_ref, args.checkout_sha, args.pr_head, args.pr_base)
            if args.event == "pull_request"
            else ""
        )
        mode, base = event_plan(args.event, pr_base, args.push_before, args.merge_base)
        print(f"mode={mode}")
        print(f"base={base}")
        return
    if args.verify_base:
        raise SystemExit(0 if base_is_ancestor(args.verify_base) else 1)
    if args.changed_from:
        print("\n".join(changed_paths_from_git(args.changed_from)))
        return
    paths = [line.strip() for line in sys.stdin if line.strip()]
    if args.requires_full:
        raise SystemExit(0 if is_workspace_wide_change(paths) else 1)
    if args.is_ci_only:
        raise SystemExit(0 if is_ci_only_change(paths) else 1)
    if args.needs_ci_smoke:
        raise SystemExit(0 if needs_ci_smoke(paths, args.packages.split()) else 1)
    flags = specialized_job_flags(paths, args.packages.split())
    for job, enabled in flags.items():
        print(f"{job}={'true' if enabled else 'false'}")
    print(f"msrv_manifests={member_manifests(paths)}")


if __name__ == "__main__":
    main()

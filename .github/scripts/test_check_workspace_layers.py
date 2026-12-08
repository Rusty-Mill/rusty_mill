"""Test the layer policy with synthetic Cargo resolve graphs, without Cargo."""
import unittest

from check_workspace_layers import package_family, workspace_layer_violations


def metadata(packages: list[tuple[str, str, str]], edges: list[tuple[str, str]]) -> dict:
    """Build members (name, layer, family) and resolved caller/target edges."""
    return {
        "workspace_root": "/work/crates/checkout",
        "workspace_members": [name for name, _, _ in packages],
        "packages": [
            {"id": name, "name": name,
             "manifest_path": f"/work/crates/checkout/crates/{family}/crates/{name}/Cargo.toml",
             "metadata": {"rusty_mill": {"layer": layer}}}
            for name, layer, family in packages
        ],
        "resolve": {"nodes": [
            {"id": name, "deps": [
                {"name": target, "pkg": target, "dep_kinds": [{"kind": None}]}
                for caller, target in edges if caller == name
            ]}
            for name, _, _ in packages
        ]},
    }


class WorkspaceLayerTests(unittest.TestCase):
    def test_clean_workspace(self) -> None:
        self.assertEqual(workspace_layer_violations(metadata([
            ("base", "foundation", "base"), ("app", "apps", "app")
        ], [("app", "base")])), [])

    def test_missing_table_key_and_invalid_values(self) -> None:
        for value in ({}, {"rusty_mill": {}}, {"rusty_mill": {"layer": "unknown"}},
                      {"rusty_mill": {"layer": []}}, {"rusty_mill": None}, None):
            with self.subTest(value=value):
                md = metadata([("base", "foundation", "base")], [])
                md["packages"][0]["metadata"] = value
                violations = workspace_layer_violations(md)
                self.assertEqual(len(violations), 1)
                self.assertIn("base: missing or unrecognized", violations[0])

    def test_upward_edge_all_dependency_kinds(self) -> None:
        for kind in (None, "dev", "build"):
            with self.subTest(kind=kind):
                md = metadata([("base", "foundation", "base"),
                               ("os", "platform", "os")], [("base", "os")])
                md["resolve"]["nodes"][0]["deps"][0]["dep_kinds"] = [{"kind": kind}]
                self.assertEqual(workspace_layer_violations(md), [
                    "upward dependency: base (foundation) -> os (platform)"
                ])

    def test_downward_edge(self) -> None:
        md = metadata([("base", "foundation", "base"),
                       ("os", "platform", "os")], [("os", "base")])
        self.assertEqual(workspace_layer_violations(md), [])

    def test_same_family_apps_edge(self) -> None:
        md = metadata([("cli", "apps", "product"),
                       ("core", "apps", "product")], [("cli", "core")])
        self.assertEqual(workspace_layer_violations(md), [])

    def test_cross_family_apps_edge(self) -> None:
        md = metadata([("cli", "apps", "one"),
                       ("core", "apps", "two")], [("cli", "core")])
        self.assertEqual(workspace_layer_violations(md), [
            "cross-family apps dependency: cli (apps) -> core (apps)"
        ])

    def test_app_shell_may_depend_on_other_families_but_not_the_reverse(self) -> None:
        md = metadata([("wheelhouse", "apps", "wheelhouse"),
                       ("core", "apps", "two")], [("wheelhouse", "core")])
        self.assertEqual(workspace_layer_violations(md), [])
        md = metadata([("wheelhouse", "apps", "wheelhouse"),
                       ("core", "apps", "two")], [("core", "wheelhouse")])
        self.assertEqual(workspace_layer_violations(md), [
            "cross-family apps dependency: core (apps) -> wheelhouse (apps)"
        ])

    def test_rusty_boot_to_rush_is_exempt(self) -> None:
        md = metadata([("rusty_boot", "tools", "rusty_boot"),
                       ("rush", "apps", "rush")], [("rusty_boot", "rush")])
        for pkg in md["packages"]:
            pkg["manifest_path"] = f"{md['workspace_root']}/crates/{pkg['name']}/Cargo.toml"
        self.assertEqual(workspace_layer_violations(md), [])

    def test_an_approved_edge_is_exact(self) -> None:
        pkgs = [("rusty_orch", "apps", "orch"), ("ai_env_manifest", "apps", "ai_env"),
                ("other", "apps", "other")]
        md = metadata(pkgs, [("rusty_orch", "ai_env_manifest")])
        self.assertEqual(workspace_layer_violations(md), [])
        md = metadata(pkgs, [("other", "ai_env_manifest")])
        self.assertEqual(workspace_layer_violations(md), [
            "cross-family apps dependency: other (apps) -> ai_env_manifest (apps)"
        ])
        md = metadata(pkgs, [("rusty_orch", "other")])
        self.assertEqual(len(workspace_layer_violations(md)), 1)

    def test_external_edges_ignored(self) -> None:
        md = metadata([("base", "foundation", "base")], [("base", "external")])
        md["packages"].append({"id": "external", "name": "external"})
        md["resolve"]["nodes"].append({"id": "external", "deps": [{"pkg": "base"}]})
        self.assertEqual(workspace_layer_violations(md), [])

    def test_windows_family_uses_workspace_relative_path(self) -> None:
        pkg = {"name": "core", "manifest_path":
               "C:\\crates\\checkout\\crates\\product\\crates\\core\\Cargo.toml"}
        self.assertEqual(package_family(pkg, "C:\\crates\\checkout"), "product")

    def test_family_skips_the_layer_directory_once_a_family_has_moved_under_it(self) -> None:
        # ADR-0003 Phase 1: crates/rustils/crates/platform-linux moved to
        # crates/platform/rustils/crates/platform-linux. The family is
        # still "rustils", not "platform" (the layer) -- collapsing every
        # crate in a layer into one fake family would silently disable the
        # cross-family apps check.
        pkg = {"name": "platform-linux", "manifest_path":
               "/work/crates/platform/rustils/crates/platform-linux/Cargo.toml"}
        self.assertEqual(package_family(pkg, "/work"), "rustils")

    def test_family_of_a_single_crate_family_moved_directly_under_its_layer(self) -> None:
        # A single-crate family (directory name == crate name) that lands
        # straight under its layer with no extra nesting, e.g.
        # crates/foundation/rpath -- family is the crate's own directory
        # name, not the layer.
        pkg = {"name": "rpath", "manifest_path": "/work/crates/foundation/rpath/Cargo.toml"}
        self.assertEqual(package_family(pkg, "/work"), "rpath")

    def test_family_before_any_move_is_unaffected_by_the_layer_skip(self) -> None:
        pkg = {"name": "rusty_boot", "manifest_path": "/work/crates/rusty_boot/Cargo.toml"}
        self.assertEqual(package_family(pkg, "/work"), "rusty_boot")

    def test_family_skips_a_libs_theme_directory_once_present(self) -> None:
        # ADR-0003 Phase 3: crates/rusty_tokio moved to
        # crates/libs/async/rusty_tokio. The family is still "rusty_tokio",
        # not "async" (the theme) -- collapsing every crate in a theme into
        # one fake family would silently disable the cross-family apps
        # check the same way the layer-only bug did in Phase 1.
        pkg = {"name": "rusty_tokio", "manifest_path":
               "/work/crates/libs/async/rusty_tokio/Cargo.toml"}
        self.assertEqual(package_family(pkg, "/work"), "rusty_tokio")

    def test_family_of_a_libs_family_with_no_theme(self) -> None:
        # Not every libs/ family has a theme -- crates/libs/rusty_adk/...
        # has no theme directory, so "rusty_adk" itself is parts[2], and
        # must not be mistaken for a theme name (it isn't one).
        pkg = {"name": "adk-core", "manifest_path":
               "/work/crates/libs/rusty_adk/crates/adk-core/Cargo.toml"}
        self.assertEqual(package_family(pkg, "/work"), "rusty_adk")

    def test_theme_skip_only_applies_within_libs_not_other_layers(self) -> None:
        # "net" etc. are only themes under libs/; a family literally named
        # "net" directly under another layer must not have its own name
        # skipped as if it were a theme wrapper.
        pkg = {"name": "net", "manifest_path": "/work/crates/apps/net/Cargo.toml"}
        self.assertEqual(package_family(pkg, "/work"), "net")


if __name__ == "__main__":
    unittest.main()

//! 3D **replay viewer**: turn a canonical match into a self-contained, playable
//! HTML scene.
//!
//! A pure consumer of [`replay_analyzer`]'s [`CanonicalMatch`] (like `scoring`,
//! `skills`, and `value`): [`scene::build_scene`] distills the resampled grid,
//! events, and detected skills into a compact [`scene::Scene`], and
//! [`render::html`] embeds it into a three.js viewer. No parsing, no I/O in the
//! core — deterministic and golden-testable; the only non-determinism is the
//! browser that renders the output.
//!
//! [`physics::build_physics_scene`] builds the same scene from a recorded
//! capture and the port's candidate run of it (ADR-0085).
//!
//! # Example
//! ```no_run
//! use replay_analyzer::{analyze::build_canonical, decode::{ReplayParser, rl_replay_adapter::RlReplayParser}};
//! use replay_skills::{detect_all, SkillConfig};
//! use replay_viewer::{build_scene, html};
//! let data = std::fs::read("match.replay").unwrap();
//! let decoded = RlReplayParser::new().parse(&data).unwrap();
//! let canonical = build_canonical(&decoded, "match");
//! let skills = detect_all(&canonical, &SkillConfig::default());
//! let scene = build_scene(&canonical, &skills.instances);
//! std::fs::write("match.html", html(&scene)).unwrap();
//! ```

pub mod impact;
pub mod physics;
pub mod playerstats;
pub mod render;
pub mod roles;
pub mod scene;
pub mod winprob;

pub use impact::attach_impact;
pub use physics::build_physics_scene;
pub use playerstats::attach_player_stats;
pub use render::{html, html_offline};
pub use roles::attach_roles;
pub use scene::{build_scene, Scene};
pub use winprob::attach_winprob;

//! This is used to run hooks.json files in your topology.
//! Flow:
//! pre
//!    - default pre-deploy actions needing to run before deploy
//! post
//!    - default post-deploy actions needing to run post after deploy (smoke test, unit testing, etc)
//! scoped
//!     - This is where you define pre/post deploy actions that need to happen in certain
//!     envs/sandboxes only. tc default pre/post are actions that will take effect in all sandboxes & envs.
//!     In the scoped section define a sandbox and or env that the specific action needs to take place in.
//!     If either sandbox or env is not defined in the scoped section (i.e. env: [] or no env) then the this is like a
//!     wildcard value. Example needing to do a smoketest on every tc create for the `dev` env. Another example would
//!     be post deploy run unittest on sandbox `stable`. In these cases where you only need one scope it is better to
//!     leave the other blank or an empty array to be consistent.
//!
//! >[!NOTE]
//! >currently pre commands use -s sandbox and -e env. when env is not supplied it falls back to "default" to follow current functionality
//!  post uses resolved {{sandbox}} and {{env}} which has the same fallback baked in as pre

use super::index;
use colored::Colorize;
use kit as u;
use serde::{
    Deserialize,
    Serialize,
    Deserializer,
    de::DeserializeOwned,
};
use crate::Topology;
use std::{
    fmt,
    str::FromStr,
};

/// deserializes the hooks, warns when malformed (ex. comand -> [Warn] skipping invalid hook...)
fn warn_parse<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let fields = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(
        fields.into_iter()
              .filter_map(|v| {
                serde_json::from_value::<T>(v).map_err(|e| eprintln!("{} skipping invalid hook entry: {}", "[Warn]".yellow(), e))
                                              .ok()
              }).collect()
    )
}

#[derive(Debug, Default, Serialize, Deserialize, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Hook {
    #[serde(default, deserialize_with = "warn_parse", skip_serializing_if="Vec::is_empty")]
    pre: Vec<HookOptions>,
    #[serde(default, deserialize_with = "warn_parse", skip_serializing_if="Vec::is_empty")]
    post: Vec<HookOptions>,
    #[serde(default, deserialize_with = "warn_parse", skip_serializing_if="Vec::is_empty")]
    scoped: Vec<Scope>,
}

impl Hook {
    fn empty_hook(&self) -> bool {
        self.pre.is_empty() && self.post.is_empty() && self.scoped.is_empty()
    }
    /// gives blocks defined under the respective phase
    fn hook_phase(&self, phase: &Phase) -> &[HookOptions] {
        match phase {
            Phase::Pre => &self.pre,
            Phase::Post => &self.post,
        }
    }
    /// collects all Phase commands where when it matches the sandbox and/or env plus the default phase block
    pub fn run_options(&self, phase: &Phase, sandbox: &str, env: &str) -> Vec<&HookOptions> {
        self.hook_phase(phase).iter()
                               .chain(
                                    self.scoped.iter()
                                               .filter(|s| s.matches(sandbox, env))
                                               .flat_map(|s| s.scope_phase(phase))
                                ).collect()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HookOptions {
    pub command: String,
    #[serde(default)]
    pub on_failure: Option<String>,
    #[serde(default)]
    pub dir: Option<String>,
}

#[derive(Debug, Default, Clone, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Scope {
    #[serde(skip_serializing_if="Option::is_none")]
    env: Option<Vec<String>>,
    #[serde(skip_serializing_if="Option::is_none")]
    sandbox: Option<Vec<String>>,
    #[serde(default, deserialize_with = "warn_parse", skip_serializing_if="Vec::is_empty")]
    pre: Vec<HookOptions>,
    #[serde(default, deserialize_with = "warn_parse", skip_serializing_if="Vec::is_empty")]
    post: Vec<HookOptions>,
}

impl Scope {
    fn scope_phase(&self, phase: &Phase) -> &[HookOptions] {
        match phase {
            Phase::Pre => &self.pre,
            Phase::Post => &self.post,
        }
    }
    /// missing or x: [] -> true
    fn selector(&self, items: &Option<Vec<String>> , opt: &str) -> bool {
        items.as_ref().is_none_or(|item| item.is_empty() || item.iter().any(|n| n == opt))
    }

    fn matches(&self, sandbox: &str, env: &str) -> bool {
        // if sandbox or env not defined then true, needs both to match if both are present
        self.selector(&self.env, env) && self.selector(&self.sandbox, sandbox)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Phase {
    Pre,
    Post,
}
#[derive(Debug, PartialEq, Eq)]
pub struct ParseError;

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("No method defined for input, use pre or post")
    }
}

impl std::error::Error for ParseError {}

impl FromStr for Phase {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_lowercase().as_str() {
            "pre" => Ok(Phase::Pre),
            "post" => Ok(Phase::Post),
            _ => Err(ParseError),
        }
    }
}

/// Loads `hooks.json` from `infra_dir`: returns an empty `Hook` if missing, prints `[Error]`
/// and runs no hooks if the file can't be parsed, and skips malformed entries with a `[Warn]`
pub fn load(infra_dir: &str) -> Hook {
    let hooks_file = format!("{}/hooks.json", infra_dir);
    if index::get().file_exists(&hooks_file) {
        let data: String = u::slurp(&hooks_file);
        // if there is any failure will warn user in stderr and return empty Hook
        serde_json::from_str(&data).unwrap_or_else(|e| {
            eprintln!("{} Skipping all hooks, failed to load hooks.json at {}: {}", "[Error]".red(), infra_dir, e);
            Hook::default()
        })
    } else {
        Hook::default()
    }
}

/// Runs the matching `pre` or `post` hooks for this sandbox/env, or only prints them when `dry_run`.
///
/// # Panics
/// 1. At runtime runc will panic when the directory does not exist.
/// 2. Internally when you do not define the proper Phase - only "pre" and "post" are valid.
pub fn run_hooks(topology: &Topology, sandbox: &str, env: &str, phase: &str, dry_run: bool) {
    let hook = &topology.hooks;
    if hook.empty_hook() {
        return;
    }
    let phase_type = phase.parse::<Phase>().unwrap_or_else(|e| {
        // this can only happen internally since the phase is hardcoded at compile time
        panic!("Invalid phase {}: {}", phase, e);
    });
    let matched_hooks = hook.run_options(&phase_type, sandbox, env);
    if matched_hooks.is_empty() {
        // return if there are no matching options in the hooks file
        return;
    }
    if !dry_run {
        println!("Running {} hooks...", phase);
    }
    for h in matched_hooks {
        if dry_run {
            println!("[dry-run] Would run {} hook: {}", phase, h.command);
            continue;
        }
        let dir = match &h.dir {
            Some(d) => d,
            None => &u::pwd(),
        };
        let (status, out, _err) = u::runc(&h.command, dir);
        if !status {
            println!("{}: {}", &h.command, out);
            if let Some(on_fail) = &h.on_failure {
                match on_fail.as_ref() {
                    "exit" => std::process::exit(1),
                    _ => println!("doing nothing"),
                }
            }
        }
    }
}

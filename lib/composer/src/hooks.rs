//! This is used to run hooks.json files in your topology.
//! Flow:
//! pre - pre-deploy actions needing run prior to a tc create
//! post - post-deploy actions needint run post tc create (smoke test, unittesting, etc)
//! scopes - this is where you define pre/post deploy actions that need to happen in certain
//!     envs only. Currently tc top level pre/post are default actions that will take affect
//!     in all sandboxes & envs. In scopes define a sandbox and or env that the specific action
//!     needs to take place in. If either sandbox or env is not defined than the "current" sandbox
//!     /env will be used to run this task. Example needing to do a smoketest on every tc create for
//!     the `dev` env. Another example would be post deploy run unittest on sandbox `stable`

use super::index;
use kit as u;
use serde_derive::{
    Deserialize,
    Serialize,
};
use crate::Topology;
use std::{
    str::FromStr,
    fmt,
};

#[derive(Debug, Default, Serialize, Deserialize, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Hook {
    pre: Vec<HookOptions>,
    post: Vec<HookOptions>,
    #[serde(skip_serializing_if="Vec::is_empty")]
    scopes: Vec<Scope>,
}

impl Hook {
    fn empty_hook(&self) -> bool {
        self.pre.is_empty() && self.post.is_empty() && self.scopes.is_empty()
    }

    fn hook_phase(&self, phase: &Phase) -> &[HookOptions] {
        match phase {
            Phase::Pre => &self.pre,
            Phase::Post => &self.post,
        }
    }

    pub fn run_options(&self, phase: &Phase, sandbox: &str, env: &str) -> Vec<&HookOptions> {
        self.hook_phase(phase).iter()
                               .chain(
                                    self.scopes.iter()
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
    #[serde(skip_serializing_if="Vec::is_empty")]
    pre: Vec<HookOptions>,
    #[serde(skip_serializing_if="Vec::is_empty")]
    post: Vec<HookOptions>,
}

impl Scope {
    fn scope_phase(&self, phase: &Phase) -> &[HookOptions] {
        match phase {
            Phase::Pre => &self.pre,
            Phase::Post => &self.post,
        }
    }

    fn selector(&self, items: &Option<Vec<String>> , opt: &str) -> bool {
        // iter thru every Option and look for hits. if Option::is_none then true,
        // so you dont have to define env or sandbox in every node. Also teating var: [] -> true
        items.as_ref().is_none_or(|item| item.is_empty() || item.iter().any(|n| n == opt))  // !TODO may want to make case insensitive and or trim?
    }

    fn matches(&self, sandbox: &str, env: &str) -> bool {
        // if sandbox or env not defined then true
        // needs both to match if both are present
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

pub fn load(infra_dir: &str) -> Hook {
    let hooks_file = format!("{}/hooks.json", infra_dir);
    if index::get().file_exists(&hooks_file) {
        let data: String = u::slurp(&hooks_file);
        // !TODO Is there a reason this needs to panic??
        // let hooks: HashMap<String, Vec<Hook>> = serde_json::from_str(&data).unwrap();
        // hooks
        serde_json::from_str(&data).unwrap_or_else(|e| {
            eprintln!("Failed to load hooks.json at {}: {}", infra_dir, e);
            std::process::exit(1)
        })
    } else {
        Hook::default()
    }
}

pub fn run_hooks(topology: &Topology, sandbox: &str, env: &str, phase: &str) {
    let hook = &topology.hooks;
    if hook.empty_hook() {
        // save the runtime on empty/missing hook.json
        return;
    }
    let phase_type = phase.parse::<Phase>().unwrap_or_else(|e| {
        eprintln!("Invalid phase {}: {}", phase, e);
        std::process::exit(1)
    });
    let matched_hooks = hook.run_options(&phase_type, sandbox, env);
    if matched_hooks.is_empty() {
        // return if there are no matching options in the hooks file
        return;
    }
    // current logic
    println!("Running {} hooks...", phase);
    for h in matched_hooks {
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

//! Network Center's choices: kept here, applied by the root service.
use crate::{root_client, saved};
use skysworthlabs_common::root::{AppRule, Link, NetConfig, NetState, RootCommand, RootResponse};
use skysworthlabs_common::NetworkView;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

pub struct Center {
    saved: PathBuf,
    root: PathBuf,
    /// Data folders holding desktop files, nearest first.
    data: Vec<PathBuf>,
    config: NetConfig,
    names: HashMap<String, Option<String>>,
    /// Why the saved choices could not be applied the last time they were sent again.
    failed: Option<String>,
    /// Said until a new choice is saved: the file with the earlier ones was damaged.
    lost: Option<String>,
}

impl Center {
    pub fn new(saved: PathBuf, root: PathBuf, data: Vec<PathBuf>) -> Self {
        let loaded = saved::load(&saved, |_: &NetConfig| true);
        let why = match &loaded {
            Ok(Some(_)) => None,
            // The service may have restarted before the root service could be told.
            Ok(None) => {
                saved::set_aside(&saved).map(|file| format!("the damaged file is {}", file.display()))
            }
            Err(e) => Some(e.clone()),
        };
        let lost = why.map(|why| format!("Your choices were lost, please make them again: {why}"));
        let config = loaded.ok().flatten().unwrap_or_default();
        Self { saved, root, data, config, names: HashMap::new(), failed: None, lost }
    }

    fn state(&self) -> Result<NetState, String> {
        match root_client::ask(&self.root, RootCommand::Network)? {
            RootResponse::Network(state) => Ok(state),
            _ => Err(root_client::OUTDATED.into()),
        }
    }

    pub fn view(&mut self) -> NetworkView {
        let (mut state, root) = match self.state() {
            Ok(state) => (Some(state), None),
            // Choices can be made without the root service too, and making one ends the warning.
            Err(reason) => {
                (None, Some(self.lost.as_ref().map_or(reason.clone(), |lost| format!("{reason} {lost}"))))
            }
        };
        // Saved as on but not running must never look like it works.
        if let Some(state) = state.as_mut().filter(|s| self.config.enabled && !s.enabled) {
            let why = self.failed.as_ref().map(|e| format!("Network Center is not running: {e}"));
            state.error = why.or(Some("Network Center is not running yet; trying again.".into()));
        }
        if let (Some(state), Some(lost)) = (state.as_mut(), &self.lost) {
            state.error = Some(lost.clone());
        }
        let running = state.iter().flat_map(|s| &s.apps).map(|a| &a.id);
        let ids: Vec<String> = running.chain(self.config.apps.keys()).cloned().collect();
        let names = ids.into_iter().filter_map(|id| self.name(&id).map(|name| (id, name))).collect();
        NetworkView { config: self.config.clone(), state, names, root }
    }

    pub fn set_enabled(&mut self, enabled: bool) -> Result<(), String> {
        let config = NetConfig { enabled, ..self.config.clone() };
        if enabled {
            let was_on = self.config.enabled;
            let result = self.apply(config);
            self.failed = None;
            // The root service may have got part of the way.
            if result.is_err() && !was_on {
                let _ = self.send(NetConfig::default());
            }
            result
        } else {
            // Off is remembered even if the root service cannot be told right now.
            self.keep(config.clone())?;
            self.send(config)
        }
    }

    pub fn set_other(&mut self, other: Link) -> Result<(), String> {
        self.apply(NetConfig { other, ..self.config.clone() })
    }

    pub fn set_rule(&mut self, id: String, rule: AppRule) -> Result<(), String> {
        let mut apps: BTreeMap<String, AppRule> = self.config.apps.clone();
        if rule == AppRule::default() {
            apps.remove(&id);
        } else {
            apps.insert(id, rule);
        }
        self.apply(NetConfig { apps, ..self.config.clone() })
    }

    /// Brings the root service back in line after either side restarted.
    pub fn reapply(&mut self) -> Result<(), String> {
        // Never used: leave the root service asleep.
        if !self.saved.exists() && self.lost.is_none() {
            return Ok(());
        }
        let result = self.state().and_then(|state| {
            if state.enabled == self.config.enabled {
                Ok(())
            } else {
                self.send(self.config.clone())
            }
        });
        self.failed = result.clone().err();
        result
    }

    /// Sends a change and keeps it only if it was accepted. While off there is nothing to apply.
    fn apply(&mut self, config: NetConfig) -> Result<(), String> {
        config.check()?;
        if config.enabled {
            self.send(config.clone())?;
        }
        self.keep(config)
    }

    fn send(&self, config: NetConfig) -> Result<(), String> {
        root_client::send(&self.root, RootCommand::SetNetwork { config })
    }

    fn keep(&mut self, config: NetConfig) -> Result<(), String> {
        saved::save(&self.saved, &config).map_err(|e| format!("Could not save the network choices: {e}"))?;
        self.lost = None;
        self.config = config;
        Ok(())
    }

    /// The app's name as the menu shows it.
    fn name(&mut self, id: &str) -> Option<String> {
        if let Some(known) = self.names.get(id) {
            return known.clone();
        }
        // An escaped group name may hold a slash; it must not choose the folder.
        let found = (!id.contains('/'))
            .then(|| {
                self.data.iter().find_map(|dir| desktop_name(&dir.join(format!("applications/{id}.desktop"))))
            })
            .flatten();
        self.names.insert(id.into(), found.clone());
        found
    }
}

/// `Name=` from the file's main section.
fn desktop_name(file: &Path) -> Option<String> {
    let text = fs::read_to_string(file).ok()?;
    text.lines()
        .skip_while(|line| *line != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| line.strip_prefix("Name="))
        .map(|name| name.trim().chars().take(80).collect())
}

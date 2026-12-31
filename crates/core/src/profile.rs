use std::collections::{BTreeMap, HashMap};

/// A slicer whose filament profiles we can read and write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Bambu,
    Prusa,
}

impl Format {
    pub fn other(self) -> Self {
        match self {
            Self::Bambu => Self::Prusa,
            Self::Prusa => Self::Bambu,
        }
    }

    pub fn app_name(self) -> &'static str {
        match self {
            Self::Bambu => "Bambu Studio",
            Self::Prusa => "PrusaSlicer",
        }
    }
}

/// A filament profile as read from disk, before any conversion.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub format: Format,
    pub name: String,
    /// Every setting as a list, since both slicers store one value per
    /// extruder or nozzle variant.
    pub values: BTreeMap<String, Vec<String>>,
    /// Names of the profiles this one builds on, lowest priority first.
    pub parents: Vec<String>,
    /// Parents that were not among the loaded files. Filled in by [`resolve`].
    pub missing_parents: Vec<String>,
}

impl Profile {
    /// The first value of a setting, or `None` when it is absent, empty or `nil`.
    pub fn get(&self, key: &str) -> Option<&str> {
        let value = self.values.get(key)?.first()?.as_str();
        (!is_unset(value)).then_some(value)
    }

    /// PrusaSlicer names building blocks `*like this*`; they are only useful as parents.
    pub fn is_abstract(&self) -> bool {
        self.name.starts_with('*') && self.name.ends_with('*')
    }
}

fn is_unset(value: &str) -> bool {
    value.is_empty() || value == "nil"
}

/// Fills in inherited settings for every profile, looking parents up by name
/// within the same slice.
pub fn resolve(profiles: &[Profile]) -> Vec<Profile> {
    let index: HashMap<(Format, &str), usize> = profiles
        .iter()
        .enumerate()
        .map(|(i, p)| ((p.format, p.name.as_str()), i))
        .collect();
    let mut done: Vec<Option<Profile>> = vec![None; profiles.len()];
    for i in 0..profiles.len() {
        resolve_one(i, profiles, &index, &mut done, &mut Vec::new());
    }
    done.into_iter().flatten().collect()
}

fn resolve_one(
    i: usize,
    profiles: &[Profile],
    index: &HashMap<(Format, &str), usize>,
    done: &mut [Option<Profile>],
    visiting: &mut Vec<usize>,
) {
    if done[i].is_some() {
        return;
    }
    visiting.push(i);
    let mut profile = profiles[i].clone();
    // Highest priority first: a setting that is already present always wins.
    for parent_name in profiles[i].parents.iter().rev() {
        let parent = index.get(&(profile.format, parent_name.as_str()));
        match parent {
            // A cycle can only come from a broken file. Ignore the back edge.
            Some(p) if visiting.contains(p) => {}
            Some(&p) => {
                resolve_one(p, profiles, index, done, visiting);
                if let Some(parent) = &done[p] {
                    for (key, value) in &parent.values {
                        let unset = profile
                            .values
                            .get(key)
                            // Bambu uses "nil" for "ask the parent"; in PrusaSlicer it
                            // is a real value meaning "use the printer's setting".
                            .is_none_or(|own| {
                                profile.format == Format::Bambu
                                    && own.first().is_none_or(|v| v == "nil")
                            });
                        if unset {
                            profile.values.insert(key.clone(), value.clone());
                        }
                    }
                    profile
                        .missing_parents
                        .extend(parent.missing_parents.iter().cloned());
                }
            }
            None => profile.missing_parents.push(parent_name.clone()),
        }
    }
    visiting.pop();
    done[i] = Some(profile);
}

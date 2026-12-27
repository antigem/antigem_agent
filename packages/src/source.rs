use super::*;
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    #[default]
    Agent,
    NativeAgent,
    Browser,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Origin {
    Local {
        path: PathBuf,
    },
    GitHub {
        owner: String,
        repo: String,
        reference: String,
        subpath: String,
        tree_hint: bool,
    },
    Marketplace {
        market: String,
        plugin: String,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub target: Target,
    pub origin: Origin,
    pub skill: Option<String>,
    pub marketplace: bool,
    pub parser: u16,
}

fn atom(v: &str) -> bool {
    (1..=100).contains(&v.len())
        && !v.starts_with(['-', '.'])
        && !v.ends_with('.')
        && !v.contains("..")
        && v.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
}
pub fn valid_ref(v: &str) -> bool {
    v.len() <= 200 && v.split('/').all(|s| atom(s) && !s.ends_with(".lock")) && !v.contains("@{")
}
pub fn immutable(v: &str) -> bool {
    v.len() == 40 && v.bytes().all(|c| c.is_ascii_hexdigit())
}
pub fn valid_path(v: &str) -> bool {
    if v.is_empty()||v.len()>512||v.contains(['\\',':','%','?','#','\0'])||
        v.chars().any(|c|c.is_control()||matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{200b}'..='\u{200f}'))||
        v.split('/').count()>MAX_DEPTH{return false}
    v.split('/').all(|part| {
        let n = normalized(part);
        let device = n.split('.').next().unwrap_or("");
        !part.is_empty()
            && part.len() <= 180
            && !n.ends_with(['.', ' '])
            && !n.starts_with(' ')
            && !matches!(
                n.as_str(),
                "" | "." | ".." | ".git" | ".hg" | ".svn" | ".env" | ".ssh" | ".netrc" | ".npmrc"
            )
            && !n.contains(['/', '\\', ':'])
            && !matches!(device, "aux" | "con" | "nul" | "prn" | "clock$")
            && !(device.len() == 4
                && device.as_bytes()[3].is_ascii_digit()
                && (device.starts_with("com") || device.starts_with("lpt")))
    })
}
pub(crate) fn relative(s: &str) -> Result<String> {
    let path = s.strip_prefix("./").unwrap_or(s).trim_end_matches('/');
    if !valid_path(path) {
        return Err(Error::Denied);
    }
    Ok(path.to_owned())
}
impl Source {
    /// Parse exactly one supported data shape. There is no shell word
    /// expansion, command substitution, option passthrough or execution.
    pub fn parse(input: &str, target: Target) -> Result<Self> {
        if input.len() > 4096
            || input.is_empty()
            || input.chars().any(char::is_control)
            || input.contains([
                ';', '|', '&', '\u{60}', '$', '<', '>', '\\', '!', '"', '\'', '(', ')', '%', '?',
                '*', '{', '}',
            ])
        {
            return Err(Error::Denied);
        }
        let tokens = input.split_ascii_whitespace().collect::<Vec<_>>();
        let mut skill = None;
        let mut marketplace = false;
        let mut reference = None;
        let mut subpath = None;
        let token = match tokens.as_slice() {
            ["/plugin", "marketplace", "add", repo] => {
                marketplace = true;
                *repo
            }
            ["/plugin", "install", entry] => {
                let (plugin, market) = entry.split_once('@').ok_or(Error::InvalidMessage)?;
                if !atom(plugin) || !atom(market) {
                    return Err(Error::Denied);
                }
                return Ok(Self {
                    origin: Origin::Marketplace {
                        plugin: plugin.into(),
                        market: market.into(),
                    },
                    marketplace: false,
                    skill: None,
                    target,
                    parser: LAYOUT_REVISION,
                });
            }
            ["agy", "plugin", "install", repo] => *repo,
            ["npx", "skills", "add", repo, "--skill", name] if atom(name) => {
                skill = Some(name.to_string());
                *repo
            }
            [repo, "--ref", rev, "--path", folder] => {
                reference = Some(*rev);
                subpath = Some(relative(folder)?);
                *repo
            }
            [repo, "--ref", rev] => {
                reference = Some(*rev);
                *repo
            }
            [repo, "--path", folder] => {
                subpath = Some(relative(folder)?);
                *repo
            }
            [repo] => *repo,
            _ => return Err(Error::Unsupported),
        };
        let origin = if token.starts_with("./") || token.starts_with('/') {
            if token.starts_with("//")
                || token.contains(['@', ':', '#'])
                || reference.is_some()
                || subpath.is_some()
                || !valid_path(&token[if token.starts_with("./") { 2 } else { 1 }..])
            {
                return Err(Error::Denied);
            }
            Origin::Local { path: token.into() }
        } else {
            let raw = token
                .strip_prefix("https://github.com/")
                .unwrap_or(token)
                .trim_end_matches('/');
            let (slug, suffix) = raw
                .split_once('@')
                .map_or((raw, None), |(r, s)| (r, Some(s)));
            if reference.is_some() && suffix.is_some() {
                return Err(Error::RequestConflict);
            }
            let parts = slug.split('/').collect::<Vec<_>>();
            let (owner, repo, tree) = match parts.as_slice() {
                [a, b] => (*a, *b, None),
                [a, b, "tree", name, tail @ ..]
                    if token.starts_with("https://github.com/") && suffix.is_none() =>
                {
                    (*a, *b, Some((*name, tail)))
                }
                _ => return Err(Error::InvalidMessage),
            };
            let repo = repo.strip_suffix(".git").unwrap_or(repo);
            if !atom(repo)
                || !atom(owner)
                || owner.len() > 39
                || owner.contains(['.', '_'])
                || owner.ends_with('-')
            {
                return Err(Error::InvalidId);
            }
            let mut rev = reference.or(suffix).unwrap_or("HEAD").to_owned();
            let mut tree_hint = false;
            let mut folder = subpath.clone().unwrap_or_default();
            if let Some((first, tail)) = tree {
                let all = std::iter::once(first)
                    .chain(tail.iter().copied())
                    .collect::<Vec<_>>()
                    .join("/");
                if reference.is_some() || subpath.is_some() {
                    if all != rev && all != format!("{rev}/{folder}") {
                        return Err(Error::RequestConflict);
                    }
                } else {
                    rev = first.into();
                    folder = tail.join("/");
                    tree_hint = !immutable(&rev) && !folder.is_empty()
                }
            }
            if !valid_ref(&rev) || !folder.is_empty() && !valid_path(&folder) {
                return Err(Error::Denied);
            }
            Origin::GitHub {
                owner: owner.to_ascii_lowercase(),
                repo: repo.to_ascii_lowercase(),
                reference: rev,
                subpath: folder,
                tree_hint,
            }
        };
        Ok(Self {
            origin,
            marketplace,
            skill,
            target,
            parser: LAYOUT_REVISION,
        })
    }
    pub fn validate(&self) -> Result<()> {
        if self.parser != LAYOUT_REVISION || self.skill.as_ref().is_some_and(|s| !atom(s)) {
            return Err(Error::InvalidMessage);
        }
        match &self.origin {
            Origin::GitHub {
                owner,
                repo,
                reference,
                subpath,
                ..
            } if atom(owner)
                && !owner.contains(['.', '_'])
                && atom(repo)
                && valid_ref(reference)
                && (subpath.is_empty() || valid_path(subpath)) =>
            {
                Ok(())
            }
            Origin::Local { path } if path.is_absolute() || path.starts_with(".") => Ok(()),
            Origin::Marketplace { market, plugin } if atom(market) && atom(plugin) => Ok(()),
            _ => Err(Error::Denied),
        }
    }
    /// Local locks contain a path digest rather than a user's home path.
    pub fn canonical(&self) -> String {
        match &self.origin {
            Origin::GitHub { owner, repo, .. } => format!("https://github.com/{owner}/{repo}"),
            Origin::Marketplace { market, plugin } => format!("marketplace:{market}/{plugin}"),
            Origin::Local { path } => {
                format!("local:{}", hash(path.as_os_str().as_encoded_bytes()))
            }
        }
    }
}

//! Store accounts and libraries.

pub mod epic;
pub mod gog;
pub mod microsoft;
pub mod steam;

use crate::data::{self, Game, Store, Token, Tokens};
use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use std::{sync::LazyLock, time::Duration};

pub static HTTP: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into()
});

pub enum Failure {
    /// The store no longer accepts the saved sign-in.
    SignedOut,
    Other(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for Failure {
    fn from(e: E) -> Self {
        Failure::Other(e.into())
    }
}

/// Reads a JSON reply. Never puts the URL in an error, as it can hold a token.
pub fn json(mut r: ureq::http::Response<ureq::Body>, what: &str) -> Result<Value> {
    let status = r.status();
    let body = r.body_mut().with_config().limit(64 << 20).read_to_string()?;
    if !status.is_success() {
        bail!("{what}: the server answered {}", status.as_u16());
    }
    serde_json::from_str(&body).map_err(|_| anyhow!("{what}: unexpected reply"))
}

pub fn s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// Result of an OAuth token request. A 400/401/403 means the grant was refused.
pub fn token_reply(r: ureq::http::Response<ureq::Body>, what: &str) -> Result<Value, Failure> {
    if matches!(r.status().as_u16(), 400 | 401 | 403) {
        return Err(Failure::SignedOut);
    }
    Ok(json(r, what)?)
}

pub fn installed(store: Store) -> Vec<Game> {
    match store {
        Store::Steam => steam::installed(),
        Store::Epic => epic::installed(),
        Store::Gog => gog::installed(),
        Store::Microsoft => microsoft::installed(),
        Store::Other => vec![],
    }
}

pub fn finish_login(store: Store, code: &str) -> Result<Token> {
    let r = match store {
        Store::Epic => epic::login(code),
        Store::Gog => gog::login(code),
        Store::Steam => bail!("Steam signs in with a QR code"),
        Store::Microsoft | Store::Other => bail!("{} has no sign-in", store.name()),
    };
    r.map_err(|f| match f {
        Failure::SignedOut => anyhow!("{} did not accept the sign-in. Please try again.", store.name()),
        Failure::Other(e) => e,
    })
}

pub fn fresh(store: Store, t: &Token) -> Result<Token, Failure> {
    if t.expires > data::now() + 120 {
        return Ok(t.clone());
    }
    match store {
        Store::Steam => steam::refresh(t),
        Store::Epic => epic::refresh(t),
        Store::Gog => gog::refresh(t),
        Store::Microsoft | Store::Other => Ok(t.clone()),
    }
}

pub fn owned(store: Store, t: &Token) -> Result<Vec<Game>> {
    match store {
        Store::Steam => steam::owned(t),
        Store::Epic => epic::owned(t),
        Store::Gog => gog::owned(t),
        Store::Microsoft | Store::Other => Ok(vec![]),
    }
}

pub struct Sync {
    pub store: Store,
    pub games: Vec<Game>,
    /// `Some(None)` means signed out by the store; `None` means no change.
    pub token: Option<Option<Token>>,
    pub error: Option<String>,
}

/// Refreshes one store. If the network fails, the cached library is kept.
pub fn sync(store: Store, tokens: &Tokens, cached: Vec<Game>) -> Sync {
    if store == Store::Other {
        // Only whether each game is still there can change.
        let there = |g: &Game| g.exec.as_ref().is_some_and(|e| std::path::Path::new(&e.program).exists());
        let games = cached.into_iter().map(|g| Game { installed: there(&g), ..g }).collect();
        return Sync { store, games, token: None, error: None };
    }
    let local = installed(store);
    let Some(t) = tokens.get(&store) else {
        return Sync { store, games: finish(store, vec![], local), token: None, error: None };
    };
    let (mut token, mut error) = (None, None);
    let owned = match fresh(store, t) {
        Ok(t2) => {
            let r = owned(store, &t2);
            if t2.access != t.access {
                token = Some(Some(t2));
            }
            r.unwrap_or_else(|e| {
                error = Some(format!("{}: {e}", store.name()));
                cached
            })
        }
        Err(Failure::SignedOut) => {
            token = Some(None);
            error = Some(format!("{} signed you out. Please sign in again.", store.name()));
            vec![]
        }
        Err(Failure::Other(e)) => {
            error = Some(format!("{}: {e}", store.name()));
            cached
        }
    };
    Sync { store, games: finish(store, owned, local), token, error }
}

fn finish(store: Store, owned: Vec<Game>, local: Vec<Game>) -> Vec<Game> {
    let mut games = data::merge(owned, local);
    if store == Store::Steam {
        steam::add_art(&mut games);
    }
    games
}

/// Runs `f` over `items` on up to 8 threads.
pub fn parallel<T: Send, R: Send>(items: Vec<T>, f: impl Fn(T) -> R + std::marker::Sync) -> Vec<R> {
    let queue = std::sync::Mutex::new(items);
    let out = std::sync::Mutex::new(vec![]);
    std::thread::scope(|sc| {
        for _ in 0..8 {
            sc.spawn(|| {
                loop {
                    let Some(i) = queue.lock().unwrap().pop() else { break };
                    let r = f(i);
                    out.lock().unwrap().push(r);
                }
            });
        }
    });
    out.into_inner().unwrap()
}

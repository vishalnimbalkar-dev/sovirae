//! Global shortcuts through org.freedesktop.portal.GlobalShortcuts, for
//! Wayland. The desktop asks the user, may give other keys than suggested,
//! and remembers the answer.
//!
//! GNOME 50 stores one list of shortcuts per app, and binding fewer of them
//! shortens that list, so the missing ones would be asked for again. The
//! shortcuts that work only while something is read are therefore held under
//! a second app ID: each set is asked for once, and closing the second one
//! gives its keys back to other apps.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use ashpd::desktop::global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut, Shortcut};
use ashpd::desktop::{CreateSessionOptions, Session};
use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use futures::{select, StreamExt};
use serde_json::{json, Value};
use speakit_app::{shortcuts, App, Dirs, ShortcutStatus};

use super::super::{emit, known_action, Answer, Event, Grant, KeySet, ACTIONS};
use crate::shell::Sender;

/// What a set's thread should do.
enum Order {
    /// Have the shortcuts bound, or not; with the keys to suggest.
    Hold(bool, Vec<(&'static str, String)>),
    /// Ask once in advance, so no question interrupts the first reading.
    Introduce,
    /// The user wants to be asked (again).
    Ask,
}

#[derive(Default)]
struct Status {
    grant: Grant,
    bound: bool,
}

static STATUS: Mutex<Option<HashMap<KeySet, Status>>> = Mutex::new(None);
static ORDERS: Mutex<Vec<(KeySet, UnboundedSender<Order>)>> = Mutex::new(Vec::new());

fn with_status<T>(set: KeySet, f: impl FnOnce(&mut Status) -> T) -> T {
    let mut all = STATUS.lock().unwrap();
    f(all.get_or_insert_with(remembered).entry(set).or_default())
}

fn order(set: KeySet, order: Order) {
    if let Some((_, tx)) = ORDERS.lock().unwrap().iter().find(|(s, _)| *s == set) {
        // Its thread runs as long as the app.
        let _ = tx.unbounded_send(order);
    }
}

fn app_id(set: KeySet) -> String {
    match set {
        KeySet::Always => super::APP_ID.into(),
        KeySet::Reading => format!("{}.playback", super::APP_ID),
    }
}

pub fn start(events: Sender) {
    for set in [KeySet::Always, KeySet::Reading] {
        let (tx, rx) = unbounded();
        ORDERS.lock().unwrap().push((set, tx));
        let events = events.clone();
        std::thread::spawn(move || futures::executor::block_on(Keeper::new(set, events).run(rx)));
    }
}

/// Holds what the current state calls for; nothing while `suspended`.
pub fn apply(core: &App, suspended: bool) {
    let settings = core.settings();
    let (on, reading) = (!settings.hotkeys_paused && !suspended, core.playback_active());
    for (set, hold) in [(KeySet::Always, on), (KeySet::Reading, on && reading)] {
        let keys = settings
            .shortcuts
            .entries()
            .iter()
            .filter_map(|(a, b, _)| Some((known_action(a)?, b.to_string())))
            .filter(|(a, _)| ACTIONS.contains(&(a, set)))
            .collect();
        order(set, Order::Hold(hold, keys));
    }
}

pub fn ask(set: KeySet) {
    order(set, Order::Ask);
}

pub fn grant(set: KeySet) -> Grant {
    with_status(set, |s| s.grant.clone())
}

pub fn status(core: &App) -> Vec<ShortcutStatus> {
    let set = |action: &str| ACTIONS.iter().find(|(a, _)| *a == action).map(|(_, s)| *s);
    core.shortcut_status(
        |a| set(a).is_some_and(|s| with_status(s, |s| s.bound && s.grant.keys.iter().any(|(k, _)| k == a))),
        |a| set(a).and_then(|s| with_status(s, |s| s.grant.problem.clone())),
    )
}

/// Opens the desktop's page for this app, where its shortcut keys can be
/// changed. Only GNOME has one.
pub fn open_system_shortcuts() -> Result<(), String> {
    let mut command = std::process::Command::new("gnome-control-center");
    command.args(["applications", super::APP_ID]);
    let mut child = command.spawn().map_err(|_| "The desktop's settings could not be opened.".to_string())?;
    // Collected when it ends, so it does not linger as a zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}

// ---- Remembered answers ----

/// The desktop does not say what it granted until asked to bind, which may
/// show a question, so the last answer is kept beside the settings.
fn file() -> Option<PathBuf> {
    Some(Dirs::standard(super::APP_ID)?.config.join("granted-shortcuts.json"))
}

fn name(set: KeySet) -> &'static str {
    match set {
        KeySet::Always => "always",
        KeySet::Reading => "reading",
    }
}

fn remembered() -> HashMap<KeySet, Status> {
    let saved: Value =
        file().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    [KeySet::Always, KeySet::Reading]
        .into_iter()
        .map(|set| {
            let entry = &saved[name(set)];
            let answer = match entry["answer"].as_str() {
                Some("granted") => Answer::Granted,
                Some("refused") => Answer::Refused,
                _ => Answer::Unasked,
            };
            let keys = entry["keys"].as_object().into_iter().flatten();
            let keys = keys.filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect();
            (set, Status { grant: Grant { answer, keys, problem: None }, bound: false })
        })
        .collect()
}

fn remember() {
    let mut out = serde_json::Map::new();
    for set in [KeySet::Always, KeySet::Reading] {
        let grant = grant(set);
        let answer = match grant.answer {
            Answer::Unasked => continue,
            Answer::Granted => "granted",
            Answer::Refused => "refused",
        };
        let keys: serde_json::Map<_, _> = grant.keys.into_iter().map(|(k, v)| (k, v.into())).collect();
        out.insert(name(set).into(), json!({ "answer": answer, "keys": keys }));
    }
    let Some(file) = file() else { return };
    let written = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&file, Value::Object(out).to_string()));
    if let Err(e) = written {
        log::warn!("shortcuts: the answer could not be saved: {e}");
    }
}

// ---- One set's thread ----

struct Keeper {
    set: KeySet,
    events: Sender,
    wanted: bool,
    keys: Vec<(&'static str, String)>,
    /// A question ordered while the desktop could not be reached.
    later: Option<Order>,
}

/// A bound session; closing it releases the keys.
type Bound = Option<Session<GlobalShortcuts>>;

impl Keeper {
    fn new(set: KeySet, events: Sender) -> Self {
        Self { set, events, wanted: false, keys: Vec::new(), later: None }
    }

    async fn run(mut self, mut orders: UnboundedReceiver<Order>) {
        // Soon at first: right after installing, or at login, the desktop
        // may not have noticed Sovirae's entry or started its service yet.
        let mut wait = Duration::from_secs(1);
        let mut told = String::new();
        loop {
            match self.connected(&mut orders).await {
                Ok(()) => return,
                Err(e) => {
                    if e.to_string() != told {
                        told = e.to_string();
                        log::warn!("shortcuts ({}): {told}", name(self.set));
                    }
                    let gone = matches!(e, ashpd::Error::PortalNotFound(_))
                        || e.to_string().contains("UnknownMethod")
                        || e.to_string().contains("UnknownInterface")
                        || e.to_string().contains("ServiceUnknown");
                    let problem = if gone {
                        "This desktop does not let apps have global shortcuts."
                    } else if e.to_string().contains("app ID") || e.to_string().contains("App info") {
                        "The desktop does not know Sovirae yet. Install Sovirae from its package, or sign out and in again."
                    } else {
                        "The desktop's shortcut service did not answer."
                    };
                    with_status(self.set, |s| {
                        s.bound = false;
                        s.grant.problem = Some(problem.into());
                    });
                    emit(&self.events, Event::ShortcutsChanged);
                }
            }
            // An order also tries again.
            let pause = async_pause(wait);
            wait = (wait * 2).min(Duration::from_secs(60));
            futures::pin_mut!(pause);
            match futures::future::select(orders.next(), pause).await {
                futures::future::Either::Left((None, _)) => return,
                futures::future::Either::Left((Some(Order::Hold(wanted, keys)), _)) => {
                    (self.wanted, self.keys) = (wanted, keys);
                }
                futures::future::Either::Left((Some(question), _)) => self.later = Some(question),
                futures::future::Either::Right(_) => {}
            }
        }
    }

    /// Works until the app ends (`Ok`) or the desktop goes away.
    async fn connected(&mut self, orders: &mut UnboundedReceiver<Order>) -> ashpd::Result<()> {
        // Our own connection for each set: the portal ties an app ID to a
        // connection at its first call, and GPUI makes calls on the one ashpd
        // shares. The ID needs an installed desktop entry of the same name;
        // without it the desktop would ask anonymously, every time.
        let connection = ashpd::zbus::Connection::session().await?;
        ashpd::register_host_app_with_connection(connection.clone(), app_id(self.set).parse()?).await?;
        let portal = GlobalShortcuts::with_connection(connection).await?;
        let mut activated = Box::pin(portal.receive_activated().await?.fuse());
        let mut changed = Box::pin(portal.receive_shortcuts_changed().await?.fuse());
        with_status(self.set, |s| s.grant.problem = None);
        let mut bound: Bound = None;
        self.settle(&portal, &mut bound).await?;
        if let Some(question) = self.later.take() {
            self.follow(question, &portal, &mut bound).await?;
        }
        loop {
            select! {
                next = orders.next() => {
                    let Some(next) = next else { return Ok(()) };
                    self.follow(next, &portal, &mut bound).await?;
                }
                pressed = activated.next() => {
                    let Some(pressed) = pressed else { return Err(ashpd::Error::NoResponse) };
                    if let Some(action) = known_action(pressed.shortcut_id()) {
                        emit(&self.events, Event::Action(action));
                    }
                }
                keys = changed.next() => {
                    let Some(keys) = keys else { return Err(ashpd::Error::NoResponse) };
                    // Also sent when a session closes; then nothing is held.
                    if bound.is_some() {
                        self.granted(keys.shortcuts());
                    }
                }
            }
        }
    }

    async fn follow(&mut self, order: Order, portal: &GlobalShortcuts, bound: &mut Bound) -> ashpd::Result<()> {
        let answer = grant(self.set).answer;
        match order {
            Order::Hold(wanted, keys) => {
                (self.wanted, self.keys) = (wanted, keys);
                // Sovirae ended before this question was answered last time.
                let first = grant(KeySet::Always).answer;
                if self.set == KeySet::Reading && answer == Answer::Unasked && first == Answer::Granted && bound.is_none() {
                    self.bind(portal, bound).await?;
                }
            }
            Order::Introduce if answer == Answer::Unasked && bound.is_none() => self.bind(portal, bound).await?,
            Order::Introduce => {}
            Order::Ask => {
                if answer == Answer::Granted {
                    // Forgets the stored list, or the desktop would say yes
                    // without showing the question.
                    release(bound).await?;
                    let session = portal.create_session(CreateSessionOptions::default()).await?;
                    let _ = portal.bind_shortcuts(&session, &[], None, BindShortcutsOptions::default()).await?.response();
                    session.close().await?;
                }
                self.bind(portal, bound).await?;
            }
        }
        self.settle(portal, bound).await
    }

    /// Binds or releases to match `wanted`. A refusal is not asked again, and
    /// a reading does not bring up a question of its own: it would cover the
    /// first one, or follow a refusal.
    async fn settle(&mut self, portal: &GlobalShortcuts, bound: &mut Bound) -> ashpd::Result<()> {
        let may_bind = match (self.set, grant(self.set).answer) {
            (_, Answer::Refused) | (KeySet::Reading, Answer::Unasked) => false,
            (KeySet::Always, Answer::Unasked) | (_, Answer::Granted) => true,
        };
        if self.wanted && bound.is_none() && may_bind {
            self.bind(portal, bound).await?;
        } else if !self.wanted && bound.is_some() {
            release(bound).await?;
            with_status(self.set, |s| s.bound = false);
            emit(&self.events, Event::ShortcutsChanged);
        }
        Ok(())
    }

    /// Returns when the user has answered, or at once if they had before.
    async fn bind(&mut self, portal: &GlobalShortcuts, bound: &mut Bound) -> ashpd::Result<()> {
        let session = portal.create_session(CreateSessionOptions::default()).await?;
        let last = grant(self.set).keys;
        let wanted: Vec<NewShortcut> = self
            .keys
            .iter()
            .map(|(action, binding)| {
                let keys = last.iter().find(|(a, _)| a == action).map_or(binding, |(_, keys)| keys);
                NewShortcut::new(*action, shortcuts::action_title(action)).preferred_trigger(trigger(keys).as_str())
            })
            .collect();
        let reply = portal.bind_shortcuts(&session, &wanted, None, BindShortcutsOptions::default()).await?.response();
        match reply {
            Ok(reply) if !reply.shortcuts().is_empty() => {
                *bound = Some(session);
                self.granted(reply.shortcuts());
            }
            Ok(_) | Err(ashpd::Error::Response(_)) => {
                let _ = session.close().await;
                log::info!("shortcuts ({}): not allowed", name(self.set));
                with_status(self.set, |s| *s = Status { grant: Grant { answer: Answer::Refused, ..Grant::default() }, bound: false });
                remember();
                emit(&self.events, Event::ShortcutsChanged);
            }
            Err(e) => return Err(e),
        }
        Ok(())
    }

    fn granted(&self, keys: &[Shortcut]) {
        let keys: Vec<_> = keys.iter().map(|s| (s.id().to_string(), readable(s.trigger_description()))).collect();
        log::info!("shortcuts ({}): {keys:?}", name(self.set));
        let first = with_status(self.set, |s| {
            let first = s.grant.answer != Answer::Granted;
            *s = Status { grant: Grant { answer: Answer::Granted, keys, problem: None }, bound: true };
            first
        });
        remember();
        emit(&self.events, Event::ShortcutsChanged);
        if first && self.set == KeySet::Always {
            // Both questions come one after the other, right at the start.
            order(KeySet::Reading, Order::Introduce);
        }
    }
}

async fn release(bound: &mut Bound) -> ashpd::Result<()> {
    match bound.take() {
        Some(session) => session.close().await,
        None => Ok(()),
    }
}

async fn async_pause(time: Duration) {
    let (tx, rx) = futures::channel::oneshot::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(time);
        let _ = tx.send(());
    });
    let _ = rx.await;
}

/// `Control+Shift+ArrowLeft` as the portal writes it: `CTRL+SHIFT+Left`.
fn trigger(binding: &str) -> String {
    let part = |p: &str| match p {
        "Control" | "Ctrl" => "CTRL".into(),
        "Shift" => "SHIFT".into(),
        "Alt" => "ALT".into(),
        "Command" | "Super" => "LOGO".into(),
        "Space" => "space".into(),
        "←" => "Left".into(),
        "→" => "Right".into(),
        "↑" => "Up".into(),
        "↓" => "Down".into(),
        p => match p.strip_prefix("Arrow") {
            Some(arrow) => arrow.into(),
            None if p.chars().count() == 1 => p.to_lowercase(),
            None => p.to_string(),
        },
    };
    binding.split('+').map(part).collect::<Vec<String>>().join("+")
}

/// GNOME describes keys as `Press <Shift><Control>space`; people expect
/// `Ctrl+Shift+Space`. Text in any other form is shown as it came.
fn readable(description: &str) -> String {
    let mut rest = description.strip_prefix("Press ").unwrap_or(description).trim();
    let mut found = Vec::new();
    while let Some((name, tail)) = rest.strip_prefix('<').and_then(|r| r.split_once('>')) {
        found.push(name);
        rest = tail;
    }
    if found.is_empty() || rest.is_empty() || rest.contains(' ') {
        return description.to_string();
    }
    let known = [("Control", "Ctrl"), ("Alt", "Alt"), ("Shift", "Shift"), ("Super", "Super")];
    if found.iter().any(|f| !known.iter().any(|(k, _)| k == f)) {
        return description.to_string();
    }
    let mut keys: Vec<String> =
        known.iter().filter(|(k, _)| found.contains(k)).map(|(_, label)| label.to_string()).collect();
    keys.push(match rest {
        "Left" => "←".into(),
        "Right" => "→".into(),
        "Up" => "↑".into(),
        "Down" => "↓".into(),
        key => {
            let mut letters = key.chars();
            letters.next().map_or(String::new(), |c| c.to_uppercase().collect::<String>() + letters.as_str())
        }
    });
    keys.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_shown_the_usual_way() {
        assert_eq!(readable("Press <Shift><Control>space"), "Ctrl+Shift+Space");
        assert_eq!(readable("Press <Shift><Control>Left"), "Ctrl+Shift+←");
        assert_eq!(readable("<Super>F9"), "Super+F9");
        assert_eq!(readable("Strg+Umschalt+Leertaste"), "Strg+Umschalt+Leertaste");
        assert_eq!(readable("Press <Hyper>a"), "Press <Hyper>a");
        assert_eq!(readable(""), "");
    }

    #[test]
    fn suggested_keys_use_the_portal_s_names() {
        assert_eq!(trigger("Control+Shift+ArrowLeft"), "CTRL+SHIFT+Left");
        assert_eq!(trigger("Control+Shift+Space"), "CTRL+SHIFT+space");
        assert_eq!(trigger("Control+Shift+R"), "CTRL+SHIFT+r");
        assert_eq!(trigger(&readable("Press <Alt><Super>Down")), "ALT+LOGO+Down");
    }
}

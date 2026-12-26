use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use glide_bus::Connection;
use iced::Subscription;
use iced::futures::channel::mpsc::Sender;
use iced::futures::{SinkExt, Stream, StreamExt};
use zbus::{Message, MessageStream, message::Type};

use super::run::blocking;

const CALL_LIMIT: Duration = Duration::from_secs(10);
const SETTLE: Duration = Duration::from_millis(300);
const REST: Duration = Duration::from_secs(2);
pub(crate) const RETRY: Duration = Duration::from_secs(10);

static SYSTEM: Mutex<Option<Connection>> = Mutex::new(None);

pub(crate) fn system() -> zbus::Result<Connection> {
    let mut shared = SYSTEM.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(bus) = shared.as_ref().filter(|bus| !bus.inner().is_closed()) {
        return Ok(bus.clone());
    }
    let bus = glide_bus::connection::Builder::system()?.method_timeout(CALL_LIMIT).build()?;
    *shared = Some(bus.clone());
    Ok(bus)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Bus {
    Session,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Source {
    pub(crate) bus: Bus,
    pub(crate) services: &'static [&'static str],
    pub(crate) filters: &'static [&'static str],
}

impl Source {
    fn rules(self) -> impl Iterator<Item = String> {
        self.services.iter().flat_map(move |service| {
            let signals = self.filters.iter().map(move |filter| format!("type='signal',sender='{service}',{filter}"));
            signals.chain(std::iter::once(format!(
                "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',\
                 member='NameOwnerChanged',arg0='{service}'"
            )))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    Started,
    Changed,
}

pub(crate) fn changes(source: Source) -> Subscription<Follow> {
    Subscription::run_with(source, |source| stream(*source))
}

fn stream(source: Source) -> impl Stream<Item = Follow> + use<> {
    iced::stream::channel(1, async move |mut out| {
        let mut first = Follow::Started;
        loop {
            let connection = match source.bus {
                Bus::Session => zbus::Connection::session().await,
                Bus::System => zbus::Connection::system().await,
            };
            if let Ok(connection) = connection {
                let _ = follow(&connection, source, first, &mut out).await;
                first = Follow::Changed;
            }
            pause(RETRY).await;
        }
    })
}

pub(crate) async fn pause(length: Duration) {
    let _ = blocking(move || std::thread::sleep(length)).await;
}

fn is_change(message: &Message) -> bool {
    message.message_type() == Type::Signal
        && message.header().member().is_none_or(|member| member.as_str() != "NameAcquired")
}

async fn follow(
    connection: &zbus::Connection, source: Source, first: Follow, out: &mut Sender<Follow>,
) -> zbus::Result<()> {
    let signals = MessageStream::from(connection)
        .take_while(|message| std::future::ready(message.is_ok()))
        .filter(|message| std::future::ready(message.as_ref().is_ok_and(is_change)));
    let signals = std::pin::pin!(signals);
    for rule in source.rules() {
        connection
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "AddMatch",
                &rule,
            )
            .await?;
    }
    relay(signals, first, out).await;
    Ok(())
}

pub(crate) async fn relay(mut signals: impl Stream + Unpin, first: Follow, out: &mut Sender<Follow>) {
    let _ = out.send(first).await;
    let mut waiting = false;
    while waiting || signals.next().await.is_some() {
        signals.by_ref().take_until(pause(SETTLE)).count().await;
        let _ = out.send(Follow::Changed).await;
        waiting = signals.by_ref().take_until(pause(REST)).count().await > 0;
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};

    use super::*;

    struct Daemon(Child);

    impl Drop for Daemon {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn no_page_asks_for_everything_below_the_root_path() {
        use crate::services::{bluetooth, dock, network, power, vpn};
        for source in [bluetooth::CHANGES, dock::CHANGES, network::CHANGES, power::CHANGES, vpn::CHANGES] {
            assert!(!source.filters.contains(&"path_namespace='/'"), "dbus-broker matches only the path '/' itself");
        }
    }

    #[test]
    fn signals_and_a_lost_service_are_reported() {
        let Ok(mut child) = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            eprintln!("no dbus-daemon; skipping");
            return;
        };
        let mut address = String::new();
        BufReader::new(child.stdout.take().expect("piped")).read_line(&mut address).expect("an address");
        let _daemon = Daemon(child);
        let connect =
            || glide_bus::connection::Builder::address(address.trim()).and_then(glide_bus::connection::Builder::build);
        let service = connect().expect("a service connection");
        service.request_name("org.glide.Test").expect("the name");
        let client = connect().expect("a client connection").into_inner();
        let source = Source { bus: Bus::Session, services: &["org.glide.Test"], filters: &["path='/here'"] };
        let (mut out, mut changes) = iced::futures::channel::mpsc::channel(1);
        std::thread::spawn(move || {
            glide_bus::block_on(async move { follow(&client, source, Follow::Started, &mut out).await })
        });
        let mut next = || glide_bus::block_on(changes.next());
        let emit = |path| service.emit_signal(None::<&str>, path, "org.glide.Test", "Changed", &()).expect("a signal");
        assert_eq!(next(), Some(Follow::Started));
        let subscribed = std::time::Instant::now();
        emit("/elsewhere");
        std::thread::sleep(SETTLE * 2);
        emit("/here");
        emit("/here");
        assert_eq!(next(), Some(Follow::Changed));
        assert!(subscribed.elapsed() >= SETTLE * 3, "a signal of another object was reported");
        drop(service);
        assert_eq!(next(), Some(Follow::Changed));
    }
}

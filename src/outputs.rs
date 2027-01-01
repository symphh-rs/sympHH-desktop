//! Which output the sound goes to: its name, for an equaliser of its own, and
//! whether headphones have just come out.
//!
//! On Linux the engine sees one output, "default", whatever the sound system
//! sends it to. PulseAudio, and PipeWire in its place, tell more, and say at
//! once when something changes. Windows and macOS are asked for the name of
//! their own output now and then.

/// What is known of an output from the kind of thing it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    Headphones,
    Speakers,
    /// A USB converter, for one, says nothing of what hangs on it.
    #[default]
    Other,
}

/// An output that sound goes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The same each time it is there.
    pub key: String,
    /// What the system calls it, to be read.
    pub name: String,
    pub kind: Kind,
}

/// What has changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    pub now: Place,
    /// Headphones, or what may be some, were pulled out or are out of reach.
    /// `now` can still be them: the sound has not gone elsewhere yet.
    pub unplugged: bool,
}

/// What a watch tells.
#[derive(Debug)]
pub enum News {
    Heard(Heard),
    /// The sound system went away, as when it is started again. What played
    /// through it has stopped, and is not always told so.
    #[cfg_attr(not(target_os = "linux"), expect(dead_code))]
    HungUp,
}

impl Kind {
    /// Whether the music is to pause when it goes, for it not to come out of
    /// the speakers.
    pub fn may_be_headphones(self) -> bool {
        self != Self::Speakers
    }

    fn of_name(name: &str) -> Self {
        let name = name.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
        if has(&["headphone", "headset", "earphone", "airpods", "buds", "hands-free"]) {
            Self::Headphones
        } else if has(&["speaker", "hdmi", "displayport", "monitor", "television"]) {
            Self::Speakers
        } else {
            Self::Other
        }
    }
}

impl Place {
    /// An output of which only the name is known.
    #[cfg(any(windows, target_os = "macos", test))]
    pub fn named(name: &str) -> Self {
        Self { key: name.into(), name: name.into(), kind: Kind::of_name(name) }
    }
}

/// Remembers where the sound went, to say what is new.
#[derive(Default)]
pub struct Watch {
    now: Option<Place>,
    /// `now` is no longer there, which has been told.
    gone: bool,
}

impl Watch {
    /// The sound goes to `place`. `is_there` says whether an output can still
    /// be heard, by its key.
    pub fn look(&mut self, place: Place, is_there: impl Fn(&str) -> bool) -> Option<Heard> {
        let was = self.now.replace(place.clone());
        let gone = was.as_ref().is_some_and(|was| !is_there(&was.key));
        let unplugged = gone && !self.gone && was.as_ref().is_some_and(|was| was.kind.may_be_headphones());
        let moved = was.as_ref() != Some(&place);
        self.gone = gone && !moved;
        (moved || unplugged).then_some(Heard { now: place, unplugged })
    }
}

#[cfg(target_os = "linux")]
pub use pulse::{answers, watch};

/// Whether there is a sound system to open an output of.
#[cfg(not(target_os = "linux"))]
pub fn answers() -> bool {
    true
}

/// Say where the sound goes, now and whenever that changes. The sound follows
/// the system's own output there, so that is the one to ask for.
#[cfg(any(windows, target_os = "macos"))]
pub fn watch(tell: impl Fn(News) + Send + 'static) {
    use cpal::traits::{DeviceTrait as _, HostTrait as _};
    const EVERY: std::time::Duration = std::time::Duration::from_secs(1);
    let name_of = |device: cpal::Device| device.description().ok().map(|device| device.name().to_string());
    let started = std::thread::Builder::new().name("outputs".into()).spawn(move || {
        let host = cpal::default_host();
        let mut watch = Watch::default();
        loop {
            if let Some(name) = host.default_output_device().and_then(name_of) {
                let is_there = |key: &str| match host.output_devices() {
                    Ok(mut devices) => devices.any(|device| name_of(device).as_deref() == Some(key)),
                    // Not known is not gone.
                    Err(_) => true,
                };
                if let Some(heard) = watch.look(Place::named(&name), is_there) {
                    tell(News::Heard(heard));
                }
            }
            std::thread::sleep(EVERY);
        }
    });
    if let Err(err) = started {
        log::warn!("where the sound goes is not watched: {err}");
    }
}

#[cfg(target_os = "linux")]
mod pulse {
    use std::ffi::{CStr, CString};
    use std::io::BufReader;
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc;
    use std::time::Duration;

    use anyhow::{Context as _, Result, ensure};
    use pulseaudio::protocol::port_info::{PortAvailable, PortType};
    use pulseaudio::protocol::{self, Command, Prop, SinkInfo, SinkInputInfo, SubscriptionMask};

    use super::{Kind, News, Place, Watch};

    /// How long the sound system may take over an answer.
    const PATIENCE: Duration = Duration::from_secs(5);
    /// Changes come in handfuls: one look for all of them.
    const HANDFUL: Duration = Duration::from_millis(40);
    /// How soon to look for a sound system that is not there, or went away.
    const AGAIN: Duration = Duration::from_secs(20);

    /// Say where the sound goes, now and whenever that changes, from a thread
    /// that sleeps in between. Says nothing where there is no PulseAudio and
    /// no PipeWire that speaks for it.
    pub fn watch(tell: impl Fn(News) + Send + 'static) {
        let started = std::thread::Builder::new().name("outputs".into()).spawn(move || {
            let mut watch = Watch::default();
            loop {
                if let Err(err) = follow(&mut watch, &tell) {
                    log::debug!("where the sound goes is not known: {err:#}");
                }
                std::thread::sleep(AGAIN);
            }
        });
        if let Err(err) = started {
            log::warn!("where the sound goes is not watched: {err}");
        }
    }

    /// Whether the sound system can be spoken to.
    pub fn answers() -> bool {
        Line::open().is_ok()
    }

    fn follow(watch: &mut Watch, tell: &impl Fn(News)) -> Result<()> {
        let (asks, events) = (Line::open()?, Line::open()?);
        let ended = listen(asks, events, watch, tell);
        tell(News::HungUp);
        ended
    }

    fn listen(mut asks: Line, mut events: Line, watch: &mut Watch, tell: &impl Fn(News)) -> Result<()> {
        let kinds = SubscriptionMask::SINK | SubscriptionMask::SINK_INPUT | SubscriptionMask::SERVER | SubscriptionMask::CARD;
        events.subscribe(kinds)?;
        let (changed, changes) = mpsc::channel();
        // Ends with its connection, or when nobody listens any more.
        std::thread::Builder::new().name("outputs-events".into()).spawn(move || {
            while events.wait().is_ok() && changed.send(()).is_ok() {}
        })?;
        loop {
            let sinks: Vec<SinkInfo> = asks.ask(&Command::GetSinkInfoList)?;
            let streams: Vec<SinkInputInfo> = asks.ask(&Command::GetSinkInputInfoList)?;
            let server: protocol::ServerInfo = asks.ask(&Command::GetServerInfo)?;
            let used = used(&sinks, &streams, server.default_sink_name.as_deref(), std::process::id());
            if let Some(heard) = used.and_then(|sink| watch.look(place(sink), |key| is_there(&sinks, key))) {
                tell(News::Heard(heard));
            }
            changes.recv().context("the sound system hung up")?;
            std::thread::sleep(HANDFUL);
            changes.try_iter().for_each(drop);
        }
    }

    /// A connection to the sound system.
    struct Line {
        socket: BufReader<UnixStream>,
        version: u16,
        asked: u32,
    }

    impl Line {
        fn open() -> Result<Self> {
            let path = pulseaudio::socket_path_from_env().context("no sound system to ask")?;
            let socket = UnixStream::connect(path)?;
            socket.set_read_timeout(Some(PATIENCE))?;
            socket.set_write_timeout(Some(PATIENCE))?;
            let mut line = Self { socket: BufReader::new(socket), version: protocol::MAX_VERSION, asked: 0 };
            let cookie = pulseaudio::cookie_path_from_env().and_then(|path| std::fs::read(path).ok()).unwrap_or_default();
            let auth = protocol::AuthParams {
                version: protocol::MAX_VERSION,
                supports_shm: false,
                supports_memfd: false,
                cookie,
            };
            let answer: protocol::AuthReply = line.ask(&Command::Auth(auth))?;
            line.version = protocol::MAX_VERSION.min(answer.version);
            let mut about = protocol::Props::new();
            about.set(Prop::ApplicationName, c"sympHH");
            line.ask::<protocol::SetClientNameReply>(&Command::SetClientName(about))?;
            Ok(line)
        }

        fn say(&mut self, command: &Command) -> Result<u32> {
            let number = self.asked;
            self.asked = self.asked.wrapping_add(1);
            protocol::write_command_message(self.socket.get_mut(), number, command, self.version)?;
            Ok(number)
        }

        fn ask<R: protocol::CommandReply>(&mut self, command: &Command) -> Result<R> {
            let number = self.say(command)?;
            let (answered, reply) = protocol::read_reply_message(&mut self.socket, self.version)?;
            ensure!(answered == number, "an answer to another question");
            Ok(reply)
        }

        fn subscribe(&mut self, kinds: SubscriptionMask) -> Result<()> {
            self.say(&Command::Subscribe(kinds))?;
            protocol::read_ack_message(&mut self.socket)?;
            // From here on it may be quiet for days.
            self.socket.get_ref().set_read_timeout(None)?;
            Ok(())
        }

        /// Until something has changed.
        fn wait(&mut self) -> Result<()> {
            protocol::read_command_message(&mut self.socket, self.version)?;
            Ok(())
        }
    }

    /// The output this program's sound goes to, which the system's mixer may
    /// have set apart from the others'. Before it has sounded, the default.
    fn used<'a>(
        sinks: &'a [SinkInfo],
        streams: &[SinkInputInfo],
        default: Option<&CStr>,
        process: u32,
    ) -> Option<&'a SinkInfo> {
        let own = streams.iter().find(|stream| {
            let whose = stream.props.get(Prop::ApplicationProcessId).map(text);
            whose.is_some_and(|whose| whose == process.to_string())
        });
        let by_stream = own.and_then(|own| sinks.iter().find(|sink| sink.index == own.sink_index));
        by_stream.or_else(|| sinks.iter().find(|sink| Some(sink.name.as_c_str()) == default))
    }

    /// A text as it is kept in an output's properties, with a zero at its end.
    fn text(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).trim_end_matches('\0').to_string()
    }

    fn said(text: &CString) -> String {
        text.to_string_lossy().trim().to_string()
    }

    fn place(sink: &SinkInfo) -> Place {
        let port = sink.ports.get(sink.active_port);
        let whole = sink.description.as_ref().map_or_else(|| said(&sink.name), said);
        // Speakers and the socket for headphones are often two ports of one output.
        let port_name = port.filter(|_| sink.ports.len() > 1).and_then(|port| port.description.as_ref()).map(said);
        let name = port_name.map_or_else(|| whole.clone(), |port| format!("{port} ({whole})"));
        Place { key: key(sink, port.map(|port| port.name.as_c_str())), kind: kind(sink, &name), name }
    }

    fn key(sink: &SinkInfo, port: Option<&CStr>) -> String {
        let port = port.map(CStr::to_string_lossy).unwrap_or_default();
        format!("{}/{port}", sink.name.to_string_lossy())
    }

    fn kind(sink: &SinkInfo, name: &str) -> Kind {
        match sink.ports.get(sink.active_port).map(|port| port.port_type) {
            Some(PortType::Headphones | PortType::Headset | PortType::Earpiece | PortType::Handsfree) => return Kind::Headphones,
            Some(PortType::Speaker | PortType::Hdmi | PortType::Tv) => return Kind::Speakers,
            _ => {}
        }
        match sink.props.get(Prop::DeviceFormFactor).map(text).as_deref() {
            Some("headphone" | "headset" | "hands-free" | "portable") => Kind::Headphones,
            Some("speaker" | "tv" | "hifi" | "car") => Kind::Speakers,
            _ => Kind::of_name(name),
        }
    }

    /// Whether this output is there, with something in its socket as far as
    /// the system can tell.
    fn is_there(sinks: &[SinkInfo], wanted: &str) -> bool {
        sinks.iter().any(|sink| {
            let ports = sink.ports.iter().filter(|port| port.available != PortAvailable::No);
            (sink.ports.is_empty() && key(sink, None) == wanted)
                || ports.into_iter().any(|port| key(sink, Some(&port.name)) == wanted)
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use pulseaudio::protocol::port_info::{PortDirection, PortInfo};

        fn port(name: &str, port_type: PortType, available: PortAvailable) -> PortInfo {
            PortInfo {
                name: CString::new(name).unwrap(),
                port_type,
                description: Some(CString::new(name).unwrap()),
                dir: PortDirection::Input,
                priority: 0,
                available,
                availability_group: None,
            }
        }

        fn sink(index: u32, name: &str, ports: Vec<PortInfo>) -> SinkInfo {
            let mut sink = SinkInfo::new_dummy(index);
            sink.name = CString::new(name).unwrap();
            sink.description = Some(CString::new(format!("{name} card")).unwrap());
            (sink.ports, sink.active_port) = (ports, 0);
            sink
        }

        #[test]
        fn the_default_output_is_used_until_the_program_has_a_stream() {
            let sinks = [sink(1, "one", vec![]), sink(2, "two", vec![])];
            assert_eq!(used(&sinks, &[], Some(c"two"), 7).unwrap().index, 2);
            assert!(used(&sinks, &[], Some(c"three"), 7).is_none());
        }

        #[test]
        fn a_port_among_several_gives_the_name_and_the_kind() {
            let both = vec![
                port("Headphones", PortType::Headphones, PortAvailable::Yes),
                port("Speaker", PortType::Speaker, PortAvailable::Unknown),
            ];
            let mut card = sink(1, "analog", both);
            assert_eq!(
                place(&card),
                Place { key: "analog/Headphones".into(), name: "Headphones (analog card)".into(), kind: Kind::Headphones }
            );
            card.active_port = 1;
            assert_eq!((place(&card).key, place(&card).kind), ("analog/Speaker".into(), Kind::Speakers));
        }

        #[test]
        fn an_output_with_one_port_or_none_goes_by_its_own_name() {
            let one = sink(1, "hifi", vec![port("[Out] Speaker", PortType::Speaker, PortAvailable::Unknown)]);
            assert_eq!(place(&one).name, "hifi card");
            let mut none = sink(2, "bluez", vec![]);
            none.props.set(Prop::DeviceFormFactor, c"headset");
            assert_eq!((place(&none).key, place(&none).kind), ("bluez/".into(), Kind::Headphones));
        }

        #[test]
        fn an_empty_socket_is_not_there() {
            let ports = vec![
                port("Headphones", PortType::Headphones, PortAvailable::No),
                port("Speaker", PortType::Speaker, PortAvailable::Unknown),
            ];
            let sinks = [sink(1, "analog", ports), sink(2, "usb", vec![])];
            let there = ["analog/Headphones", "analog/Speaker", "usb/", "gone/"].map(|key| is_there(&sinks, key));
            assert_eq!(there, [false, true, true, false]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Heard, Kind, Place, Watch};

    fn place(key: &str, kind: Kind) -> Place {
        Place { key: key.into(), name: key.into(), kind }
    }

    #[test]
    fn a_name_tells_the_kind() {
        let kinds = ["External Headphones", "MacBook Pro Speakers", "Speakers (Realtek(R) Audio)", "Kaori's AirPods", "DAC"]
            .map(|name| Place::named(name).kind);
        assert_eq!(kinds, [Kind::Headphones, Kind::Speakers, Kind::Speakers, Kind::Headphones, Kind::Other]);
    }

    #[test]
    fn headphones_that_come_out_are_told_once() {
        let (ears, room) = (place("ears", Kind::Headphones), place("room", Kind::Speakers));
        let mut watch = Watch::default();
        assert_eq!(watch.look(ears.clone(), |_| true), Some(Heard { now: ears.clone(), unplugged: false }));
        assert_eq!(watch.look(ears.clone(), |_| true), None);
        // The socket is empty before the sound has moved.
        let empty = |key: &str| key != "ears";
        assert_eq!(watch.look(ears.clone(), empty), Some(Heard { now: ears.clone(), unplugged: true }));
        assert_eq!(watch.look(ears.clone(), empty), None);
        assert_eq!(watch.look(room.clone(), empty), Some(Heard { now: room, unplugged: false }));
        assert_eq!(watch.look(ears.clone(), |_| true), Some(Heard { now: ears, unplugged: false }));
    }

    #[test]
    fn going_elsewhere_by_choice_is_not_coming_out() {
        let (ears, room) = (place("ears", Kind::Headphones), place("room", Kind::Speakers));
        let mut watch = Watch::default();
        watch.look(ears.clone(), |_| true);
        assert_eq!(watch.look(room.clone(), |_| true), Some(Heard { now: room, unplugged: false }));
        // Speakers that go, a screen that is switched off, pause nothing.
        assert_eq!(watch.look(ears.clone(), |key| key != "room"), Some(Heard { now: ears, unplugged: false }));
    }

    #[test]
    fn a_converter_that_goes_at_once_counts_as_headphones() {
        let (usb, room) = (place("usb", Kind::Other), place("room", Kind::Speakers));
        let mut watch = Watch::default();
        watch.look(usb, |_| true);
        assert_eq!(watch.look(room.clone(), |key| key != "usb"), Some(Heard { now: room, unplugged: true }));
    }
}

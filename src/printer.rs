//! Verbindung zum Drucker über USB (HID) in einem eigenen Thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::sleep;
use std::time::Duration;

use eframe::egui;
use hidapi::{HidApi, HidDevice};

use crate::bitmap::Bitmap;
use crate::label::Label;
use crate::protocol::encode;

const VENDOR: u16 = 0x1820;
/// T50M Pro in seinen bekannten Ausführungen.
const PRODUCTS: [u16; 3] = [0x2073, 0x2076, 0x207F];
const REPORT: usize = 64;

const BUF_FULL: u8 = 0x10;
const STATUS: u8 = 0x11;
const CHECK: u8 = 0x12;
const START: u8 = 0x13;
const STOP: u8 = 0x14;
const ROLL: u8 = 0x30;
const NEXT: u8 = 0x5C;

const IDLE_POLL: Duration = Duration::from_millis(1500);

type Result<T> = std::result::Result<T, String>;

/// 64-Byte-Pakete senden und empfangen. Eigener Trait, damit Tests ohne Gerät laufen.
pub trait Link {
    fn send(&mut self, report: &[u8; REPORT]) -> Result<()>;
    /// Nächste Antwort oder `None` nach Ablauf der Zeit.
    fn receive(&mut self, timeout_ms: i32) -> Result<Option<[u8; REPORT]>>;
}

impl Link for HidDevice {
    fn send(&mut self, report: &[u8; REPORT]) -> Result<()> {
        // Windows erwartet vorneweg die Report-Nummer (hier immer 0).
        let mut data = [0u8; REPORT + 1];
        data[1..].copy_from_slice(report);
        self.write(&data).map(|_| ()).map_err(|_| "Verbindung zum Drucker verloren".into())
    }

    fn receive(&mut self, timeout_ms: i32) -> Result<Option<[u8; REPORT]>> {
        let mut buf = [0u8; REPORT];
        match self.read_timeout(&mut buf, timeout_ms) {
            Ok(0) => Ok(None),
            Ok(_) => Ok(Some(buf)),
            Err(_) => Err("Verbindung zum Drucker verloren".into()),
        }
    }
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Status {
    buffer_full: bool,
    busy: bool,
    pub printing: bool,
    pages: u16,
    /// Verhindert das Drucken.
    pub error: Option<&'static str>,
    pub warning: Option<&'static str>,
}

fn parse_status(r: &[u8; REPORT]) -> Status {
    let b = &r[1..9];
    let checks = [
        (b[2] & 0x08, "Deckel ist offen", true),
        (b[0] & 0x10, "Rolle sitzt nicht richtig", true),
        (b[0] & 0x02, "Keine Etiketten erkannt", true),
        (b[0] & 0x08, "Etikett unbekannt", false),
        (b[0] & 0x04, "Etiketten sind aufgebraucht", true),
        (b[0] & 0x40, "Akku ist schwach", false),
        (b[0] & 0x20, "Rolle geht zur Neige", false),
        (b[1] & 0x08, "Druckkopf ist zu heiß", true),
    ];
    let hit = checks.iter().find(|c| c.0 != 0);
    Status {
        buffer_full: b[0] & 1 != 0,
        busy: b[1] & 4 != 0,
        printing: b[2] & 0x40 != 0,
        pages: u16::from_le_bytes([b[4], b[5]]),
        error: hit.filter(|c| c.2).map(|c| c.1),
        warning: hit.filter(|c| !c.2).map(|c| c.1),
    }
}

pub struct Printer<L: Link> {
    link: L,
}

impl<L: Link> Printer<L> {
    /// Der Drucker beantwortet jeden Befehl und jedes fertige Datenpaket genau einmal.
    fn request(&mut self, data: &[u8], timeout_ms: i32) -> Result<[u8; REPORT]> {
        // Verspätete Antworten auf frühere Befehle verwerfen.
        while self.link.receive(0)?.is_some() {}
        for part in data.chunks(REPORT) {
            let mut report = [0u8; REPORT];
            report[..part.len()].copy_from_slice(part);
            self.link.send(&report)?;
        }
        self.link.receive(timeout_ms)?.ok_or_else(|| "Der Drucker antwortet nicht".into())
    }

    fn command(&mut self, cmd: u8, value: u16, extra: u16) -> Result<[u8; REPORT]> {
        let [vh, vl] = value.to_be_bytes();
        let [eh, el] = extra.to_be_bytes();
        self.request(&[0xC0, 0x40, vh, vl, cmd, 0, 8, 0, eh, el], 5000)
    }

    pub fn status(&mut self) -> Result<Status> {
        Ok(parse_status(&self.command(STATUS, 0, 0)?))
    }

    pub fn roll(&mut self) -> Result<Option<Label>> {
        let r = self.command(ROLL, 0, 0)?;
        Ok(Label::from_roll(u16::from_le_bytes([r[16], r[17]]), r[19], r[20], r[18]))
    }

    fn ok_status(&mut self) -> Result<Status> {
        let s = self.status()?;
        s.error.map_or(Ok(s), |e| Err(e.into()))
    }

    /// Wartet, bis der Drucker wieder Daten annimmt.
    fn wait_for_buffer(&mut self, cancel: &AtomicBool) -> Result<()> {
        for _ in 0..1500 {
            check_cancel(cancel)?;
            if !self.ok_status()?.buffer_full {
                return Ok(());
            }
            sleep(Duration::from_millis(20));
        }
        Err("Der Drucker nimmt keine Daten an".into())
    }

    /// Druckt und meldet nach jedem Schritt das laufende Etikett. Ablauf und
    /// Wartezeiten entsprechen der Web-App.
    pub fn print(&mut self, job: &Job, mut progress: impl FnMut(u16)) -> Result<()> {
        let copies = job.copies.max(1);
        let page = |end| encode(&job.page, &job.label, job.landscape, job.density, end);
        let last = page(true);
        let middle = if copies > 1 { page(false) } else { Vec::new() };

        self.command(CHECK, 0, 0)?;
        let mut tries = 0;
        loop {
            sleep(Duration::from_millis(500));
            let s = self.ok_status()?;
            if s.printing {
                return Err("Der Drucker druckt gerade noch".into());
            }
            if !s.busy {
                break;
            }
            tries += 1;
            if tries > 20 {
                return Err("Der Drucker ist beschäftigt".into());
            }
        }

        self.command(START, 1, 0)?;
        let result = self.send_pages(&middle, &last, copies, &job.cancel, &mut progress);
        if result.is_err() {
            // Nie mitten im Auftrag stehen lassen.
            if self.status().is_ok_and(|s| s.printing) {
                let _ = self.command(STOP, 0, 0);
            }
        }
        result
    }

    fn send_pages(
        &mut self,
        middle: &[Vec<u8>],
        last: &[Vec<u8>],
        copies: u16,
        cancel: &AtomicBool,
        progress: &mut impl FnMut(u16),
    ) -> Result<()> {
        let pause = || sleep(Duration::from_millis(100));
        for copy in 1..=copies {
            progress(copy);
            let chunks = if copy == copies { last } else { middle };
            let speed = if chunks.len() > 1 { 20 } else { 60 };
            for chunk in chunks {
                self.wait_for_buffer(cancel)?;
                self.command(NEXT, chunk.len() as u16, 0)?;
                pause();
                self.request(chunk, 10_000)?;
                pause();
                self.command(BUF_FULL, chunk.len() as u16, speed)?;
                pause();
            }
        }
        for _ in 0..240 {
            check_cancel(cancel)?;
            let s = self.ok_status()?;
            if !s.printing {
                return Ok(());
            }
            progress((s.pages + 1).min(copies));
            sleep(Duration::from_millis(300));
        }
        Err("Der Drucker wird nicht fertig".into())
    }
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) { Err("Druck abgebrochen".into()) } else { Ok(()) }
}

pub struct Job {
    pub page: Bitmap,
    pub label: Label,
    pub landscape: bool,
    pub density: u8,
    pub copies: u16,
    /// Von der Oberfläche gesetzt, um den Auftrag abzubrechen.
    pub cancel: Arc<AtomicBool>,
}

pub enum Event {
    /// Kein Drucker gefunden oder Verbindung verloren.
    Offline(String),
    Online(Status, Option<Label>),
    Progress(u16),
    Done(Result<()>),
}

/// Vorführung ohne Gerät (`--demo`): tut so, als wäre eine Rolle 40 × 30 mm eingelegt.
pub fn demo(ctx: egui::Context) -> (Sender<Job>, Receiver<Event>) {
    let (jobs, job_rx) = channel::<Job>();
    let (event_tx, events) = channel();
    let _ = event_tx.send(Event::Online(Status::default(), Some(Label::DEFAULT)));
    std::thread::spawn(move || {
        for job in job_rx {
            let mut result = Ok(());
            for n in 1..=job.copies {
                let _ = event_tx.send(Event::Progress(n));
                ctx.request_repaint();
                sleep(Duration::from_millis(700));
                result = check_cancel(&job.cancel);
                if result.is_err() {
                    break;
                }
            }
            let _ = event_tx.send(Event::Done(result));
            ctx.request_repaint();
        }
    });
    (jobs, events)
}

/// Startet den Druck-Thread. Ergebnisse kommen über den Empfänger.
pub fn start(ctx: egui::Context) -> (Sender<Job>, Receiver<Event>) {
    let (jobs, job_rx) = channel::<Job>();
    let (event_tx, events) = channel();
    std::thread::spawn(move || {
        let emit = |e: Event| {
            let alive = event_tx.send(e).is_ok();
            ctx.request_repaint();
            alive
        };
        let mut api = HidApi::new().ok();
        let mut printer: Option<Printer<HidDevice>> = None;
        loop {
            if printer.is_none() {
                printer = api.as_mut().and_then(open).map(|link| Printer { link });
            }
            let state = match &mut printer {
                Some(p) => p.status().and_then(|s| Ok(Event::Online(s, p.roll()?))),
                None => Err("Drucker nicht gefunden. Einschalten und per USB verbinden.".into()),
            };
            if !emit(state.unwrap_or_else(|e| {
                printer = None;
                Event::Offline(e)
            })) {
                return;
            }
            match job_rx.recv_timeout(IDLE_POLL) {
                Ok(job) => {
                    let result = match &mut printer {
                        Some(p) => p.print(&job, |n| {
                            emit(Event::Progress(n));
                        }),
                        None => Err("Drucker nicht verbunden".into()),
                    };
                    emit(Event::Done(result));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    (jobs, events)
}

fn open(api: &mut HidApi) -> Option<HidDevice> {
    api.refresh_devices().ok()?;
    let info = api
        .device_list()
        .find(|d| d.vendor_id() == VENDOR && PRODUCTS.contains(&d.product_id()) && d.usage_page() == 0xFF00)?;
    api.open_path(info.path()).ok()
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::protocol::decompress;

    /// Nachgebauter Drucker: nimmt Befehle und Daten an und merkt sich, was ankommt.
    #[derive(Default)]
    struct Fake {
        replies: VecDeque<[u8; REPORT]>,
        commands: Vec<u8>,
        expect: usize,
        data: Vec<u8>,
        streams: Vec<Vec<u8>>,
        cover_open: bool,
        printing: bool,
    }

    impl Link for Fake {
        fn send(&mut self, r: &[u8; REPORT]) -> Result<()> {
            if self.expect > 0 {
                let n = self.expect.min(REPORT);
                self.data.extend(&r[..n]);
                self.expect -= n;
                if self.expect > 0 {
                    return Ok(());
                }
                self.streams.push(std::mem::take(&mut self.data));
            } else {
                assert_eq!(r[..2], [0xC0, 0x40]);
                if r[4] != STATUS {
                    self.commands.push(r[4]);
                }
                if r[4] == NEXT {
                    self.expect = u16::from_be_bytes([r[2], r[3]]).into();
                }
            }
            let mut reply = [0u8; REPORT];
            if self.cover_open {
                reply[3] |= 0x08;
            }
            if self.printing {
                reply[3] |= 0x40;
            }
            self.replies.push_back(reply);
            Ok(())
        }

        fn receive(&mut self, _: i32) -> Result<Option<[u8; REPORT]>> {
            Ok(self.replies.pop_front())
        }
    }

    fn job(copies: u16) -> Job {
        let mut page = Bitmap::new(320, 240);
        page.data[..5000].fill(1);
        Job { page, label: Label::DEFAULT, landscape: true, density: 4, copies, cancel: Arc::default() }
    }

    #[test]
    fn ganzer_auftrag() {
        let mut p = Printer { link: Fake::default() };
        let mut seen = Vec::new();
        p.print(&job(2), |n| seen.push(n)).unwrap();
        assert_eq!(p.link.commands, [CHECK, START, NEXT, BUF_FULL, NEXT, BUF_FULL]);
        assert_eq!(seen, [1, 2]);
        // Druckende nur im letzten Etikett: Bit 3 im dritten Puffer.
        let ends: Vec<u8> = p.link.streams.iter().map(|s| decompress(s)[2 * 4096 + 2] & 8).collect();
        assert_eq!(ends, [0, 8]);
    }

    #[test]
    fn abbruch_sendet_keine_daten() {
        let mut p = Printer { link: Fake::default() };
        let job = job(50);
        job.cancel.store(true, Ordering::Relaxed);
        assert_eq!(p.print(&job, |_| {}), Err("Druck abgebrochen".into()));
        assert_eq!(p.link.commands, [CHECK, START]);
    }

    #[test]
    fn offener_deckel_startet_keinen_druck() {
        let mut p = Printer { link: Fake { cover_open: true, ..Fake::default() } };
        assert_eq!(p.print(&job(1), |_| {}), Err("Deckel ist offen".into()));
        assert_eq!(p.link.commands, [CHECK]);
    }

    #[test]
    fn laufender_druck_wird_nicht_gestoert() {
        let mut p = Printer { link: Fake { printing: true, ..Fake::default() } };
        assert!(p.print(&job(1), |_| {}).is_err());
        assert_eq!(p.link.commands, [CHECK]);
    }
}

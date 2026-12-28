//! Die Leitung zu Mailservern, die kein HTTP sprechen. Verschlüsselt mit dem, was Windows mitbringt,
//! also gelten auch dessen Zertifikate. Abschalten lässt sich die Prüfung nicht.

use crate::{Erg, Fehler, netz::GRENZE};
use deskpulse_kern::{t, tf};
use schannel::{
    schannel_cred::{Direction, Protocol, SchannelCred},
    tls_stream::{Builder, HandshakeError, TlsStream},
};
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

/// So lange darf es dauern, bis der Server die Verbindung annimmt.
const VERBINDEN: Duration = Duration::from_secs(10);
/// So lange darf er über einer Antwort sitzen.
pub(super) const ANTWORT: Duration = Duration::from_secs(60);
/// Länger ist keine ehrliche Zeile. Listen mit Kennungen großer Ordner brauchen aber Platz.
const ZEILE: usize = 16 << 20;

/// Wie die Verbindung geschützt wird.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Schutz {
    /// Vom ersten Byte an.
    Gleich,
    /// Erst offen, dann mit STARTTLS. Kann der Server das nicht, geht nichts weiter.
    Danach,
    /// Gar nicht. Nur für den Testserver auf diesem PC.
    Keiner,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ziel {
    pub host: String,
    pub port: u16,
    pub schutz: Schutz,
}

impl Ziel {
    pub fn neu(host: &str, port: u16, schutz: Schutz) -> Self {
        Self { host: host.into(), port, schutz }
    }
}

enum Strom {
    Offen(TcpStream),
    Sicher(Box<TlsStream<TcpStream>>),
    #[cfg(test)]
    Probe(Box<dyn ReadWrite>),
}

#[cfg(test)]
trait ReadWrite: Read + Write {}
#[cfg(test)]
impl<T: Read + Write> ReadWrite for T {}

impl Strom {
    /// Die Verbindung selbst. Eine Kopie davon hat unter Windows ihre eigene Wartezeit.
    fn socke(&self) -> Option<&TcpStream> {
        match self {
            Self::Offen(s) => Some(s),
            Self::Sicher(s) => Some(s.get_ref()),
            #[cfg(test)]
            Self::Probe(_) => None,
        }
    }

    fn lesen(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Offen(s) => s.read(b),
            Self::Sicher(s) => s.read(b),
            #[cfg(test)]
            Self::Probe(s) => s.read(b),
        }
    }

    fn schreiben(&mut self, b: &[u8]) -> io::Result<()> {
        match self {
            Self::Offen(s) => s.write_all(b),
            Self::Sicher(s) => s.write_all(b).and_then(|()| s.flush()),
            #[cfg(test)]
            Self::Probe(s) => s.write_all(b),
        }
    }
}

pub(super) struct Leitung {
    strom: Strom,
    da: Vec<u8>,
    ab: usize,
}

pub(super) fn fehler(e: &io::Error) -> Fehler {
    match e.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => Fehler::Netz(t!("Der Server antwortet nicht.").into()),
        ErrorKind::ConnectionRefused => Fehler::Netz(t!("Der Server nimmt keine Verbindung an.").into()),
        _ => Fehler::Netz(t!("Die Verbindung brach ab.").into()),
    }
}

/// Was beim Verschlüsseln schiefging. Am Zertifikat liegt es bei allen Nummern, die Windows dafür vergibt.
fn unsicher(e: &io::Error) -> Fehler {
    let nr = e.raw_os_error().unwrap_or(0) as u32;
    // Falscher Name, unbekannte Stelle, abgelaufen.
    let zertifikat = nr >> 16 == 0x800B || matches!(nr, 0x8009_0322 | 0x8009_0325 | 0x8009_0327 | 0x8009_0328);
    if zertifikat { Fehler::Unsicher(t!("Windows vertraut dem Zertifikat des Servers nicht.").into()) } else { fehler(e) }
}

fn verschluesseln(host: &str, s: TcpStream) -> Erg<Strom> {
    let recht = SchannelCred::builder()
        .enabled_protocols(&[Protocol::Tls12, Protocol::Tls13])
        .acquire(Direction::Outbound)
        .map_err(|e| fehler(&e))?;
    let mut wie = Builder::new();
    #[cfg(test)]
    tests::auch_trauen(&mut wie);
    match wie.domain(host).connect(recht, s) {
        Ok(s) => Ok(Strom::Sicher(Box::new(s))),
        Err(HandshakeError::Failure(e)) => Err(unsicher(&e)),
        Err(HandshakeError::Interrupted(_)) => Err(Fehler::Netz(t!("Der Server antwortet nicht.").into())),
    }
}

fn wartezeit(s: &TcpStream) -> Erg<()> {
    let alles = || {
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(ANTWORT))?;
        s.set_write_timeout(Some(ANTWORT))
    };
    alles().map_err(|e: io::Error| fehler(&e))
}

fn hin(host: &str, port: u16) -> Erg<TcpStream> {
    let alle: Vec<_> =
        (host, port).to_socket_addrs().map_err(|_| Fehler::Netz(t!("Diesen Server gibt es nicht.").into()))?.collect();
    let mut grund = Fehler::Netz(t!("Diesen Server gibt es nicht.").into());
    for a in alle {
        match TcpStream::connect_timeout(&a, VERBINDEN) {
            Ok(s) => return Ok(s),
            Err(e) => grund = fehler(&e),
        }
    }
    Err(grund)
}

impl Leitung {
    /// Bei `Schutz::Danach` ist sie noch offen, bis `schuetzen` kommt.
    pub fn neu(z: &Ziel) -> Erg<Self> {
        if z.schutz == Schutz::Keiner && z.host != "127.0.0.1" {
            return Err(Fehler::Unsicher(t!("Ohne Verschlüsselung ginge das Passwort offen durchs Netz.").into()));
        }
        let s = hin(&z.host, z.port)?;
        wartezeit(&s)?;
        let strom = if z.schutz == Schutz::Gleich { verschluesseln(&z.host, s)? } else { Strom::Offen(s) };
        Ok(Self { strom, da: vec![], ab: 0 })
    }

    #[cfg(test)]
    pub fn probe(strom: impl Read + Write + 'static) -> Self {
        Self { strom: Strom::Probe(Box::new(strom)), da: vec![], ab: 0 }
    }

    /// Nach STARTTLS. Was der Server vorher schon geschickt hat, könnte jemand dazwischengeschoben haben.
    pub fn schuetzen(&mut self, host: &str) -> Erg<()> {
        if self.ab < self.da.len() {
            return Err(Fehler::Unsicher(t!("Der Server schickt etwas, bevor die Verbindung sicher ist.").into()));
        }
        let s = self.strom.socke().and_then(|s| s.try_clone().ok());
        let s = s.ok_or_else(|| Fehler::Netz(t!("Die Verbindung brach ab.").into()))?;
        wartezeit(&s)?;
        self.strom = verschluesseln(host, s)?;
        Ok(())
    }

    pub fn geduld(&self, d: Duration) -> Erg<()> {
        self.strom.socke().map_or(Ok(()), |s| s.set_read_timeout(Some(d))).map_err(|e| fehler(&e))
    }

    pub fn schreiben(&mut self, daten: &[u8]) -> Erg<()> {
        self.strom.schreiben(daten).map_err(|e| fehler(&e))
    }

    fn nachladen(&mut self) -> io::Result<()> {
        if self.ab > 0 {
            self.da.drain(..self.ab);
            self.ab = 0;
        }
        let mut stueck = [0; 16 << 10];
        match self.strom.lesen(&mut stueck)? {
            0 => Err(ErrorKind::UnexpectedEof.into()),
            n => {
                self.da.extend_from_slice(&stueck[..n]);
                Ok(())
            }
        }
    }

    /// Eine Zeile ohne ihr Ende. `None`, wenn in der Wartezeit nichts kam, die Leitung steht dann noch.
    pub fn zeile_oder_nichts(&mut self) -> Erg<Option<Vec<u8>>> {
        let mut gesucht = 0;
        loop {
            if let Some(i) = self.da[self.ab + gesucht..].iter().position(|b| *b == b'\n') {
                let ende = self.ab + gesucht + i;
                let mut z = self.da[self.ab..ende].to_vec();
                self.ab = ende + 1;
                if z.last() == Some(&b'\r') {
                    z.pop();
                }
                return Ok(Some(z));
            }
            gesucht = self.da.len() - self.ab;
            if gesucht > ZEILE {
                return Err(Fehler::Antwort(t!("eine viel zu lange Zeile").into()));
            }
            match self.nachladen() {
                Ok(()) => {}
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) && gesucht == 0 => return Ok(None),
                Err(e) => return Err(fehler(&e)),
            }
        }
    }

    pub fn zeile(&mut self) -> Erg<Vec<u8>> {
        self.zeile_oder_nichts()?.ok_or_else(|| Fehler::Netz(t!("Der Server antwortet nicht.").into()))
    }

    /// Legt eine gelesene Zeile wieder vorn hin.
    pub fn zurueck(&mut self, zeile: &[u8]) {
        let rest = self.da.split_off(self.ab);
        self.da = [zeile, b"\r\n", &rest].concat();
        self.ab = 0;
    }

    pub fn genau(&mut self, n: usize) -> Erg<Vec<u8>> {
        if n > GRENZE {
            return Err(Fehler::Fehlt(tf!("Das ist mit {} MB zu groß.", n >> 20)));
        }
        while self.da.len() - self.ab < n {
            self.nachladen().map_err(|e| fehler(&e))?;
        }
        let aus = self.da[self.ab..self.ab + n].to_vec();
        self.ab += n;
        Ok(aus)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        static TRAUEN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    }

    /// Nur im Test: dieses eine Zertifikat gilt auch.
    pub fn auch_trauen(b: &mut Builder) {
        TRAUEN.with_borrow(|t| {
            if let Some(pem) = t {
                use schannel::{cert_context::CertContext, cert_store::*};
                let mut da = Memory::new().unwrap().into_store();
                da.add_cert(&CertContext::from_pem(pem).unwrap(), CertAdd::Always).unwrap();
                b.cert_store(da);
            }
        });
    }

    #[test]
    #[ignore = "braucht werkzeug/tlsserver.py, das startet ihn"]
    fn verschluesselt() {
        let port = |i| std::env::var("TLS_PORTS").unwrap().split(',').nth(i).unwrap().parse().unwrap();
        let trauen = |was: &str| TRAUEN.set(Some(std::fs::read_to_string(std::env::var(was).unwrap()).unwrap()));
        let z = |i, s| Ziel::neu("localhost", port(i), s);
        // Ein Zertifikat, das niemand kennt.
        let r = Leitung::neu(&z(0, Schutz::Gleich)).err();
        assert!(matches!(r, Some(Fehler::Unsicher(_))), "{r:?}");
        // Eins, dem Windows glaubt, aber für einen anderen Namen.
        trauen("TLS_FREMD");
        let r = Leitung::neu(&z(3, Schutz::Gleich)).err();
        assert!(matches!(r, Some(Fehler::Unsicher(_))), "{r:?}");
        trauen("TLS_GUT");
        let mut l = Leitung::neu(&z(0, Schutz::Gleich)).unwrap();
        assert_eq!(l.zeile().unwrap(), b"* OK sicher");
        // So wartet IDLE: Kommt nichts, steht die Leitung noch, und danach geht es weiter.
        l.geduld(Duration::from_millis(500)).unwrap();
        l.schreiben(b"warten\r\n").unwrap();
        assert!(l.zeile_oder_nichts().unwrap().is_none());
        l.geduld(ANTWORT).unwrap();
        assert_eq!(l.zeile().unwrap().len(), 200_008);
        let danach = |i| {
            let mut l = Leitung::neu(&z(i, Schutz::Danach)).unwrap();
            assert_eq!(l.zeile().unwrap(), b"* OK offen");
            l.schreiben(b"a1 STARTTLS\r\n").unwrap();
            assert_eq!(l.zeile().unwrap(), b"a1 OK los");
            l.schuetzen("localhost").map(|()| l)
        };
        assert_eq!(danach(1).unwrap().zeile().unwrap(), b"* OK sicher");
        assert!(matches!(danach(2).err(), Some(Fehler::Unsicher(_))));
        TRAUEN.set(None);
        assert!(matches!(danach(1).err(), Some(Fehler::Unsicher(_))));
    }
}

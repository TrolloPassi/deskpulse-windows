"""Packt target/fassung/DeskPulse.exe als Paket für den Microsoft Store: target/store/DeskPulse.msix.

    python werkzeug/fassung.py
    python werkzeug/storepaket.py --version 1.2.0 --name 12345Firma.DeskPulse --herausgeber "CN=…" --anzeige "Firma"
Name, Herausgeber und Anzeigename stehen im Partner Center unter „Produktidentität“ und müssen genau stimmen.
Ohne sie entsteht ein Paket nur zum Ansehen. Signiert wird nichts, das macht der Store. Hochgeladen auch nichts.
"""
import argparse, hashlib, pathlib, re, shutil, subprocess, sys
from xml.sax.saxutils import escape, quoteattr

from PIL import Image

HIER = pathlib.Path(__file__).resolve().parent.parent
EXE = HIER / "target/fassung/DeskPulse.exe"
ZIEL = HIER / "target/store"
KITS = pathlib.Path("C:/Program Files (x86)/Windows Kits/10/bin")

# „DeskPulse“ allein ist im Store vergeben. Der Name im Paket muss der reservierte sein.
TITEL = "DeskPulse Central"

# `StartupTask` heißt hier genauso wie in app/src/system.rs. Der Store fragt, wozu `runFullTrust` nötig ist:
# DeskPulse ist ein gewöhnliches Windows-Programm und braucht Anmeldung, Tresor und Dateien wie jedes andere.
MANIFEST = """<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
  xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
  xmlns:desktop="http://schemas.microsoft.com/appx/manifest/desktop/windows10"
  xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
  IgnorableNamespaces="uap desktop rescap">
  <Identity Name={name} Publisher={herausgeber} Version="{version}" ProcessorArchitecture="x64"/>
  <Properties>
    <DisplayName>{titel}</DisplayName>
    <PublisherDisplayName>{anzeige}</PublisherDisplayName>
    <Logo>bilder\\Store.png</Logo>
  </Properties>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.19041.0" MaxVersionTested="10.0.26100.0"/>
  </Dependencies>
  <Resources>
    <Resource Language="en-US"/>
    <Resource Language="de-DE"/>
  </Resources>
  <Applications>
    <Application Id="DeskPulse" Executable="DeskPulse.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="{titel}" Description="Mail, calendar, tickets, servers and remote access in one app"
        BackgroundColor="transparent" Square150x150Logo="bilder\\Kachel.png" Square44x44Logo="bilder\\Symbol.png"/>
      <Extensions>
        <desktop:Extension Category="windows.startupTask" Executable="DeskPulse.exe" EntryPoint="Windows.FullTrustApplication">
          <desktop:StartupTask TaskId="DeskPulse" Enabled="false" DisplayName="{titel}"/>
        </desktop:Extension>
      </Extensions>
    </Application>
  </Applications>
  <Capabilities>
    <Capability Name="internetClient"/>
    <Capability Name="privateNetworkClientServer"/>
    <rescap:Capability Name="runFullTrust"/>
  </Capabilities>
</Package>
"""


def bilder(ordner):
    """Aus dem Symbol der App. Ohne die Fassungen für die Taskleiste setzte Windows es auf eine farbige Platte."""
    ico = Image.open(HIER / "app/symbol.ico")
    gross = ico.ico.getimage((256, 256)).convert("RGBA")

    def bild(name, kante, rand=0.0):
        innen = round(kante * (1 - 2 * rand))
        b = Image.new("RGBA", (kante, kante))
        b.paste(gross.resize((innen, innen), Image.LANCZOS), ((kante - innen) // 2,) * 2)
        b.save(ordner / name)

    for faktor in (100, 125, 150, 200, 400):
        for name, kante, rand in (("Store", 50, 0), ("Kachel", 150, 0.17), ("Symbol", 44, 0)):
            bild(f"{name}.scale-{faktor}.png", (kante * faktor + 50) // 100, rand)
    for kante in (16, 20, 24, 30, 32, 40, 48, 64, 256):
        for art in ("", "_altform-unplated", "_altform-lightunplated"):
            bild(f"Symbol.targetsize-{kante}{art}.png", kante)


def werkzeug(name):
    alle = sorted(KITS.glob(f"10.*/x64/{name}.exe"), key=lambda p: [int(t) for t in p.parts[-3].split(".")])
    return alle[-1] if alle else sys.exit(f"{name}.exe fehlt. Es gehört zum Windows SDK.")


def lauf(*befehl):
    r = subprocess.run([str(b) for b in befehl], capture_output=True, text=True, errors="replace")
    if r.returncode:
        sys.exit(r.stdout[-3000:] + r.stderr)


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--version", default="1.0.0")
    a.add_argument("--name", default="DeskPulse.Probe")
    a.add_argument("--herausgeber", default="CN=DeskPulse Probe")
    a.add_argument("--anzeige", default="DeskPulse Probe")
    w = a.parse_args()
    # Der Store verlangt vorn mehr als 0 und behält sich die vierte Stelle vor.
    if not re.fullmatch(r"[1-9]\d{0,4}\.\d{1,5}\.\d{1,5}", w.version) or any(int(t) > 65535 for t in w.version.split(".")):
        sys.exit("Die Version braucht drei Zahlen, die erste über 0. Zum Beispiel 1.0.0.")
    if not EXE.exists():
        sys.exit("Erst python werkzeug/fassung.py, dann dieses hier.")
    inhalt = ZIEL / "inhalt"
    shutil.rmtree(ZIEL, ignore_errors=True)
    (inhalt / "bilder").mkdir(parents=True)
    shutil.copyfile(EXE, inhalt / "DeskPulse.exe")
    bilder(inhalt / "bilder")
    text = MANIFEST.format(titel=TITEL, name=quoteattr(w.name), herausgeber=quoteattr(w.herausgeber), anzeige=escape(w.anzeige), version=f"{w.version}.0")
    (inhalt / "AppxManifest.xml").write_text(text, encoding="utf-8")
    pri, conf = werkzeug("makepri"), ZIEL / "bilder.xml"
    lauf(pri, "createconfig", "/cf", conf, "/dq", "en-US", "/o")
    # Sonst teilt makepri die Bilder nach Größe auf eigene Dateien auf, die nur in einem Bündel etwas nützen.
    conf.write_text(re.sub(r"<packaging>.*?</packaging>", "", conf.read_text(encoding="utf-8"), flags=re.S), encoding="utf-8")
    lauf(pri, "new", "/pr", inhalt, "/cf", conf, "/of", inhalt / "resources.pri", "/mn", inhalt / "AppxManifest.xml", "/o")
    paket = ZIEL / "DeskPulse.msix"
    lauf(werkzeug("makeappx"), "pack", "/d", inhalt, "/p", paket, "/o")
    daten = paket.read_bytes()
    if w.name == a.get_default("name"):
        print("Nur zum Ansehen: Ohne --name und --herausgeber aus dem Partner Center nimmt es der Store nicht.")
    print(f"{paket}\n{len(daten) / 1e6:.1f} MB, SHA-256 {hashlib.sha256(daten).hexdigest()}")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()

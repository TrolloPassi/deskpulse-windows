"""Prüft, ob die App nur Mailservern glaubt, deren Zertifikat stimmt. Alles bleibt auf diesem PC.

    python werkzeug/tlsserver.py

Startet auf 127.0.0.1 zwei winzige Server mit frischen Zertifikaten, eins für localhost und eins für
einen anderen Namen, und lässt den Test `verschluesselt` darauf los. Braucht `pip install cryptography`.
"""
import datetime, os, socket, ssl, subprocess, sys, tempfile, threading, time
from pathlib import Path

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import rsa
from cryptography.x509.oid import NameOID


def zertifikat(ort, name):
    k = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    n = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, name)])
    jetzt = datetime.datetime.now(datetime.timezone.utc)
    z = (x509.CertificateBuilder().subject_name(n).issuer_name(n).public_key(k.public_key())
         .serial_number(x509.random_serial_number())
         .not_valid_before(jetzt - datetime.timedelta(days=1)).not_valid_after(jetzt + datetime.timedelta(days=1))
         .add_extension(x509.SubjectAlternativeName([x509.DNSName(name)]), False)
         .add_extension(x509.BasicConstraints(True, None), True).sign(k, hashes.SHA256()))
    pem = ort / f"{name}.pem"
    pem.write_bytes(z.public_bytes(serialization.Encoding.PEM))
    voll = ort / f"{name}.voll.pem"
    voll.write_bytes(pem.read_bytes() + k.private_bytes(
        serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
    c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    c.load_cert_chain(voll)
    return pem, c


def bedienen(s, c, danach):
    try:
        if danach:
            s.sendall(b"* OK offen\r\n")
            s.recv(100)
            # Beim zweiten Mal schiebt jemand dem Client noch etwas unter.
            s.sendall(b"a1 OK los\r\n" + (b"* OK untergeschoben\r\n" if danach == 2 else b""))
        s = c.wrap_socket(s, server_side=True)
        s.sendall(b"* OK sicher\r\n")
        s.recv(100)
        time.sleep(2)
        s.sendall(b"* gross " + b"x" * 200_000 + b"\r\n")
        s.recv(100)
    except OSError:
        pass
    finally:
        s.close()


def oeffnen(c, danach=0):
    h = socket.create_server(("127.0.0.1", 0))

    def lauf():
        while True:
            threading.Thread(target=bedienen, args=(h.accept()[0], c, danach), daemon=True).start()
    threading.Thread(target=lauf, daemon=True).start()
    return str(h.getsockname()[1])


def main():
    with tempfile.TemporaryDirectory() as ort:
        gut, c = zertifikat(Path(ort), "localhost")
        fremd, f = zertifikat(Path(ort), "mail.firma.example")
        umgebung = {**os.environ, "TLS_PORTS": ",".join([oeffnen(c), oeffnen(c, 1), oeffnen(c, 2), oeffnen(f)]),
                    "TLS_GUT": str(gut), "TLS_FREMD": str(fremd)}
        sys.exit(subprocess.run(["cargo", "test", "-q", "-p", "deskpulse-konto", "--lib", "verschluesselt", "--",
                                 "--ignored", "--nocapture"], env=umgebung, cwd=Path(__file__).parent.parent).returncode)


if __name__ == "__main__":
    main()

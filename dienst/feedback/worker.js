// Nimmt Meldungen aus DeskPulse an und legt sie als Issue in ein privates Repo. Nur hier liegt der Schlüssel zu GitHub.
// Gespeichert wird nichts, auch keine IP-Adresse. Sie zählt nur kurz mit, damit niemand das Repo zuschüttet.

const HOECHSTENS = 60_000; // GitHub nimmt je Issue 65536 Zeichen.
const FASSUNG = /^\d{1,3}\.\d{1,3}\.\d{1,3}$/;

const antwort = (status, inhalt) => Response.json(inhalt, { status, headers: { "cache-control": "no-store" } });

/** In einem Block, damit nichts darin als Link, Bild oder Erwähnung gilt. Er endet erst mit längeren Strichen als im Text. */
export function block(text) {
  const lang = Math.max(3, ...[...text.matchAll(/`+/g)].map((m) => m[0].length + 1));
  const zaun = "`".repeat(lang);
  return `${zaun}text\n${text}\n${zaun}`;
}

/** Die erste Zeile, die jemand selbst schrieb. Steht in der App unter der Überschrift. */
export function titel(text) {
  const zeile = text.split("\n").map((z) => z.trim()).filter(Boolean)[1] ?? "Meldung";
  return zeile.replace(/[@#`<>\[\]]/g, "").replace(/\p{C}/gu, " ").slice(0, 80).trim() || "Meldung";
}

/** Liest nie mehr, als erlaubt ist, egal was der Absender über die Länge behauptet. */
async function lesen(request) {
  const leser = request.body?.getReader();
  if (!leser) return null;
  const teile = [];
  let da = 0;
  for (;;) {
    const { done, value } = await leser.read();
    if (done) break;
    da += value.length;
    if (da > HOECHSTENS * 2) {
      await leser.cancel();
      return null;
    }
    teile.push(value);
  }
  return new Blob(teile).text();
}

export default {
  async fetch(request, env) {
    if (request.method !== "POST" || new URL(request.url).pathname !== "/meldung") return antwort(404, { fehler: "nichts da" });
    // Browser schicken das von fremden Seiten aus nicht ohne Rückfrage, und die beantwortet hier niemand.
    if (!request.headers.get("content-type")?.startsWith("application/json")) return antwort(415, { fehler: "kein JSON" });
    const wer = request.headers.get("cf-connecting-ip") ?? "?";
    if (!(await env.JE_ABSENDER.limit({ key: wer })).success || !(await env.ALLE.limit({ key: "alle" })).success) {
      return antwort(429, { fehler: "zu viele" });
    }
    let m;
    try {
      m = JSON.parse((await lesen(request)) ?? "");
    } catch {
      return antwort(400, { fehler: "nicht zu lesen" });
    }
    const text = typeof m?.text === "string" ? m.text.trim() : "";
    if (!text || text.length > HOECHSTENS || !FASSUNG.test(m.fassung ?? "")) return antwort(400, { fehler: "nicht zu lesen" });
    const r = await fetch(`https://api.github.com/repos/${env.REPO}/issues`, {
      method: "POST",
      headers: {
        authorization: `Bearer ${env.GITHUB_TOKEN}`,
        accept: "application/vnd.github+json",
        "user-agent": "deskpulse-feedback",
        "x-github-api-version": "2022-11-28",
      },
      body: JSON.stringify({ title: `${m.fassung}: ${titel(text)}`, body: block(text), labels: ["neu"] }),
    });
    // Warum GitHub nicht will, geht den Absender nichts an.
    if (!r.ok) return antwort(502, { fehler: "GitHub nahm es nicht" });
    return antwort(201, { nummer: (await r.json()).number });
  },
};

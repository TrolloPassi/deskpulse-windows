// node --test dienst/feedback/test.mjs
import assert from "node:assert/strict";
import { test } from "node:test";
import worker, { block, titel } from "./worker.js";

const env = (je = true, alle = true) => ({
  REPO: "x/y",
  GITHUB_TOKEN: "probe",
  JE_ABSENDER: { limit: async () => ({ success: je }) },
  ALLE: { limit: async () => ({ success: alle }) },
});
let gesendet;
const github = (status) => {
  gesendet = [];
  globalThis.fetch = async (url, o) => (gesendet.push([url, o]), Response.json({ number: 7, message: "geheimer Grund" }, { status }));
};
const ruf = (inhalt, { art = "application/json", methode = "POST", pfad = "/meldung", e = env() } = {}) =>
  worker.fetch(
    new Request(`https://feedback.example${pfad}`, {
      method: methode,
      headers: { "content-type": art },
      body: methode === "GET" ? undefined : typeof inhalt === "string" ? inhalt : JSON.stringify(inhalt),
    }),
    e,
  );
const gut = { fassung: "1.3.0", text: "Was ging schief?\nDie Liste ruckelt @jemand\n\nTechnik\nDeskPulse: 1.3.0" };

test("eine Meldung wird ein Issue", async () => {
  github(201);
  const r = await ruf(gut);
  assert.equal(r.status, 201);
  assert.deepEqual(await r.json(), { nummer: 7 });
  const [url, o] = gesendet[0];
  assert.equal(url, "https://api.github.com/repos/x/y/issues");
  const b = JSON.parse(o.body);
  assert.equal(b.title, "1.3.0: Die Liste ruckelt jemand");
  assert.ok(b.body.startsWith("```text\n"));
});

test("was nicht passt, kommt nie bei GitHub an", async () => {
  github(201);
  const nein = async (soll, ...a) => assert.equal((await ruf(...a)).status, soll);
  await nein(404, gut, { methode: "GET" });
  await nein(404, gut, { pfad: "/" });
  await nein(415, gut, { art: "text/plain" });
  await nein(400, "{");
  await nein(400, "null");
  await nein(400, { ...gut, text: " " });
  await nein(400, { ...gut, text: ["a"] });
  await nein(400, { ...gut, fassung: "1.3.0\n@x" });
  await nein(400, { ...gut, text: "x".repeat(60_001) });
  await nein(400, { ...gut, text: "x".repeat(500_000) });
  await nein(429, gut, { e: env(false) });
  await nein(429, gut, { e: env(true, false) });
  assert.equal(gesendet.length, 0);
});

test("der Grund von GitHub bleibt hier", async () => {
  github(401);
  const r = await ruf(gut);
  assert.equal(r.status, 502);
  assert.ok(!(await r.text()).includes("geheimer"));
});

test("aus dem Block kommt nichts heraus", () => {
  assert.ok(block("a\n```\n@x\n````").startsWith("`````text\n"));
  assert.equal(titel("Was ging schief?"), "Meldung");
  assert.equal(titel("Was?\n<img>@#`[]\u0000"), "img");
});

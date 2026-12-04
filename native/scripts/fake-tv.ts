#!/usr/bin/env bun
// A fake `tv` CLI for tv-smoke's tests: a tiny model of the TV (foreground app, the native app's screens and the log lines it
// writes), so the plan can be run end to end without any TV. As a CLI it keeps its state in $FAKE_TV_DIR (state.json,
// calls.jsonl); options come from $FAKE_TV_OPTS (JSON). It never opens a socket.
import { appendFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { APP_ID, KEYS, type Result, type Tv } from "./tv-smoke";

export interface FakeOpts {
  original?: string;
  /** Afspil opens the login instead of playing */
  loggedOut?: boolean;
  /** the media server never answers loadCompleted */
  noLoadCompleted?: boolean;
  /** GUIDE arrives as an unknown scancode */
  guideUnbound?: boolean;
  /** every `keys` call from this one on fails (the TV went away) */
  failKeysFrom?: number;
  /** every title is encrypted */
  allEncrypted?: boolean;
  /** `keys` takes this long (ms, real time: the CLI only) */
  slowKeysMs?: number;
}

export interface FakeState {
  fg: string; running: boolean; mode: string; focus: "menu" | "rows"; menu: number; tile: number; menuOpen: boolean;
  held: number | null; vod: number | null; paused: boolean; ch: number; pos: number; log: string[]; keysCalls: number;
}

export const initialState = (o: FakeOpts = {}): FakeState => ({
  fg: o.original ?? "com.webos.app.home", running: false, mode: "browse", focus: "menu", menu: 0, tile: 0, menuOpen: false,
  held: null, vod: null, paused: false, ch: 0, pos: 12000, log: [], keysCalls: 0,
});

const OK = '{"returnValue": true}';
const byButton = new Map(Object.values(KEYS).map((k) => [k.button, k]));
const EXTRA_SCANCODE: Record<string, number> = { GUIDE: 458, LIST: 1056 };

export class FakeTv implements Tv {
  calls: string[][] = [];
  constructor(public s: FakeState = initialState(), public o: FakeOpts = {}) {}

  private put(line: string) { this.s.log.push(`${(this.s.log.length * 0.5).toFixed(3).padStart(8)} ${line}`); }

  private start() {
    this.s.running = true;
    this.s.log = [];
    Object.assign(this.s, { mode: "browse", focus: "menu", menu: 0, tile: 0, menuOpen: false, held: null, vod: null, paused: false, ch: 0 });
    for (const l of ["start 0.7.1 APPID=Some(\"org.bolli.dr.native\")", "luna ready as com.webos.media.client.x", "screensaver: registered as bolli", "first frame", "video window 1 placed: true"]) this.put(l);
    this.put("page /: 12 rows");
  }

  private reset() {
    Object.assign(this.s, { mode: "browse", focus: "menu", menu: 0, tile: 0, menuOpen: false, vod: null, paused: false });
    this.put("page /: 12 rows");
  }

  private tune(ch: number) {
    this.s.ch = ch;
    this.put(`zap: DR${ch + 1}`);
    this.load(`_l${ch}`);
    this.put(`zap DR${ch + 1}: 900 ms (n 1, median 900)`);
  }

  private load(id: string) {
    this.put(`load (80 ms) -> {"mediaId":"${id}", "returnValue": true}`);
    if (this.o.noLoadCompleted) return;
    this.put(`loadCompleted, play (20 ms): ${OK}`);
    this.put("picture after 400 ms");
  }

  private startVod(tile: number) {
    const s = this.s;
    if (this.o.loggedOut) { s.mode = "login"; return; }
    if (s.held === tile) { this.put(`vod 100${tile}: continues at ${s.pos} ms without loading`); s.held = null; s.paused = false; s.mode = "vod"; return; }
    const enc = this.o.allEncrypted || tile === 2;
    this.put(`vod 100${tile}: Hls https://d.example/${enc ? "encrypted/" : ""}m.m3u8`);
    if (enc) { this.put("hlsproxy: listening on 127.0.0.1:5555"); this.put("hlsproxy: GET /m.m3u8 -> 200 OK 1B 3ms"); }
    this.load(`_m${tile}`);
    s.vod = tile; s.mode = "vod"; s.paused = false; s.menuOpen = false;
  }

  private press(b: string) {
    const s = this.s;
    if (b === "HOME" && s.running && s.fg === APP_ID) { s.fg = "com.webos.app.home"; this.put("sdl event 0x104 window 0"); this.put("app hidden: Visibility {}"); return; }
    if (!s.running || s.fg !== APP_ID) return;
    const k = byButton.get(b);
    if (!k) return;
    const scan = k.scancode ?? EXTRA_SCANCODE[b];
    if (b === "GUIDE" && this.o.guideUnbound) this.put(`unknown key: scancode ${scan} keycode 0x0 (bind it in keys.conf: list=${scan} / guide=${scan})`);
    else this.put(`key ${k.log} (${scan})`);
    const key = Object.entries(KEYS).find(([, v]) => v === k)![0];
    const digit = /^\d$/.test(key) ? Number(key) : -1;
    if (key === "RED") return this.reset();
    switch (s.mode) {
      case "browse":
        if (digit === 5) { s.mode = "live"; s.menu = 1; this.tune(0); this.put("video window 1056 120 780 440: true"); return; }
        if (digit >= 1 && digit <= 4) { s.mode = "liveplayer"; s.ch = digit - 1; return; }
        if (digit === 8) { this.put("page /dokumentar: 5 rows"); return; }
        if (digit === 9) { this.put("page /nyheder: 7 rows"); return; }
        if (key === "GREEN") { if (!this.o.loggedOut) this.put("page /mit-indhold: 4 rows"); return; }
        if (key === "YELLOW") { s.mode = "other"; return; }
        if (s.focus === "menu") {
          if (key === "RIGHT") {
            s.menu++;
            if (s.menu === 2) this.put("page /kategorier: 6 rows");
            if (s.menu === 3) this.put("page /ramasjang: 9 rows");
            if (s.menu === 4) this.put("video window 1212 120 624 351: true");
          }
          if (key === "DOWN") s.focus = "rows";
          return;
        }
        if (key === "UP") s.focus = "menu";
        else if (key === "RIGHT") s.tile = Math.min(s.tile + 1, 5);
        else if (key === "OK") {
          if (s.tile === 1 || s.tile === 2) { this.put(`detail /program/t${s.tile}: 0 episodes, 2 rows`); s.mode = "detail"; } else s.mode = "grid";
        }
        return;
      case "grid": if (key === "BACK") s.mode = "browse"; return;
      case "detail":
        if (key === "BACK") s.mode = "browse";
        else if (key === "OK") this.startVod(s.tile);
        return;
      case "login": if (key === "BACK") s.mode = "detail"; return;
      case "vod":
        if (s.menuOpen) { if (key === "BACK") s.menuOpen = false; return; }
        if (key === "DOWN") s.menuOpen = true;
        else if (key === "RIGHT" || key === "LEFT") this.put(`seek,"position":${s.pos += key === "RIGHT" ? 10000 : -10000} -> ${OK}`);
        else if (key === "PAUSE" || (key === "OK" && !s.paused)) { this.put(`pause -> ${OK}`); this.put('media event: {"paused":true}'); s.paused = true; }
        else if (key === "PLAY" || key === "OK") { this.put(`play -> ${OK}`); this.put('media event: {"playing":true}'); s.paused = false; }
        else if (key === "BACK") { this.put(`pause -> ${OK}`); s.held = s.vod; s.mode = "detail"; }
        return;
      case "live": if (digit >= 1 && digit <= 4) { s.mode = "liveplayer"; s.ch = digit - 1; } return;
      case "liveplayer":
        if (s.menuOpen) { if (key === "BACK") s.menuOpen = false; return; }
        if (key === "CHUP") this.tune(s.ch + 1);
        else if (key === "CHDOWN") this.tune(Math.max(0, s.ch - 1));
        else if (digit >= 1 && digit <= 4 && digit - 1 !== s.ch) this.tune(digit - 1);
        else if (key === "PAUSE") { this.put(`pause -> ${OK}`); s.paused = true; }
        else if (key === "PLAY" && s.paused) { s.paused = false; this.load(`_r${s.ch}`); }
        else if (key === "DOWN") s.menuOpen = true;
        else if (key === "BACK") s.mode = "live";
        return;
      default: return;
    }
  }

  async call(args: string[]): Promise<Result> {
    this.calls.push(args);
    const s = this.s;
    const [cmd, ...a] = args;
    const ok = (out = ""): Result => ({ code: 0, out, err: "" });
    switch (cmd) {
      case "fg": return ok(`{\n    "appId": "${s.fg}",\n    "returnValue": true\n}`);
      case "launch":
        if (a[0] === APP_ID) {
          if (!s.running) this.start();
          else if (s.fg !== APP_ID) this.put("app shown: Visibility {}");
        }
        s.fg = a[0];
        return ok(OK);
      case "close":
        if (a[0] === APP_ID) s.running = false;
        if (s.fg === a[0]) s.fg = "com.webos.app.home";
        return ok(OK);
      case "keys":
        if (this.o.failKeysFrom !== undefined && ++s.keysCalls >= this.o.failKeysFrom) return { code: 1, out: "", err: "ssh: connect to host 192.0.2.1 port 22: Operation timed out" };
        for (const b of a) this.press(b);
        return ok(a.map((b) => `sent ${b}`).join("\n"));
      case "shot": writeFileSync(a[0], "fake png"); return ok(a[0]);
      case "luna": return ok(OK);
      case "run": {
        const cmdline = a[0];
        const tail = /tail -n \+(\d+)/.exec(cmdline);
        if (cmdline.includes("@@LINES")) return ok(`@@LINES ${s.log.length}${tail ? "\n" + s.log.slice(Number(tail[1]) - 1).join("\n") : ""}`);
        if (cmdline.startsWith("cat ")) return ok(s.log.join("\n"));
        if (cmdline.includes("mediaId")) {
          const ids = [...s.log.join("\n").matchAll(/"mediaId":\s*"([^"]+)"/g)];
          return ok(ids.length ? `"mediaId":"${ids[ids.length - 1][1]}"` : "");
        }
        if (cmdline === "fake-hold") { if (s.running) this.put("key Hold"); return ok(); }
        return { code: 1, out: "", err: `fake tv: unknown command ${cmdline}` };
      }
      default: return { code: 1, out: "", err: `fake tv: unknown subcommand ${cmd}` };
    }
  }
}

if (import.meta.main) {
  const dir = process.env.FAKE_TV_DIR!;
  const opts: FakeOpts = JSON.parse(process.env.FAKE_TV_OPTS ?? "{}");
  const stateFile = join(dir, "state.json");
  const tv = new FakeTv(existsSync(stateFile) ? JSON.parse(readFileSync(stateFile, "utf8")) : initialState(opts), opts);
  const args = process.argv.slice(2);
  appendFileSync(join(dir, "calls.jsonl"), `${JSON.stringify(args)}\n`);
  if (args[0] === "keys" && opts.slowKeysMs) await Bun.sleep(opts.slowKeysMs);
  const r = await tv.call(args);
  writeFileSync(stateFile, JSON.stringify(tv.s));
  if (r.out) console.log(r.out);
  if (r.err) console.error(r.err);
  process.exit(r.code);
}

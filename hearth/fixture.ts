import { listen } from "./apps/helper/src/socket";
import { OwnSessions } from "./apps/helper/src/service/own";
import { OwnWake } from "./apps/helper/src/service/own-wake";
import { ServerCan } from "./apps/helper/src/service/can";
import { existsSync, writeFileSync } from "node:fs";
// Run only in the disposable home prepared by smoke.py.
if (!process.env.HOME || process.env.HEARTH_HOME !== process.env.HOME + "/helper" || process.env.CODEX_HOME !== process.env.HOME)
  throw Error("Expected isolated test paths");
const can = new ServerCan();
can.update(["wakes", "threads", "own_claude", "typed_turns"]);
const id = "11111111-1111-4111-8111-111111111111";
let waiting = [],
  sent = false;
async function rpc(name, args) {
  if (name === "own_typed") {
    writeFileSync(process.env.HEARTH_HOME + "/turns", JSON.stringify([args.p_turn, args.p_state]) + "\n", { flag: "a" });
    return { ok: true };
  }
  if (name === "own_begin") return { own: id, person: "demo", computer: "test", name: "Test-Bridge" };
  if (name === "own_wakes") return { ok: true, messages: waiting, more: 0, held: false };
  if (name === "own_wake_mark") {
    if (args.p_state === "turn_ended") writeFileSync(process.env.HEARTH_HOME + "/finished", JSON.stringify(args.p_ids));
    if (args.p_state === "read" && args.p_ids[0] === waiting[0]?.id) writeFileSync(process.env.HEARTH_HOME + "/read", "yes");
    waiting = [];
    return { ok: true };
  }
  if (name === "own_waiting") return { ok: true, total: 5, items: [] };
  if (name === "own_status") return { ok: true, computer: "TestLocal" };
  return { ok: true };
}
const own = new OwnSessions({
  home: {},
  rpc,
  sessions: {},
  state: {},
  machineSecret: "synthetic",
  log: console.log,
  can,
  onChange: (v, w) => wake.ownChanged(v, w),
});
const wake = new OwnWake({
  own,
  rpc,
  can,
  configDir: process.env.HOME,
  computer: () => "test",
  version: "test",
  log: console.log,
  isStopped: () => false,
  cardIds: () => [],
});
const socket = await listen(process.env.HEARTH_HOME + "/helper.sock", async (m, gone, send, peer) => {
  if (m.kind === "codex-enter") return own.codexInput.enter(m, gone, send, peer);
  console.log(m.kind, m.tool ?? "");
  if (m.kind === "own-begin") return own.begin(m.key, m.cwd);
  if (m.kind === "own-hold")
    return own.hold(m.own, m.key, m.cwd, gone, undefined, undefined, m.codexWake ? (v) => wake.listenCodex(v, send) : undefined);
  if (m.kind === "own") return own.call(m.own, m.key, m.tool, m.args, m.call, m.cwd, undefined, false, undefined, m.origin);
  return { ok: false, text: "unused" };
});
console.log("listening");
setInterval(() => {
  if (!sent && existsSync(process.env.HEARTH_HOME + "/start")) {
    sent = true;
    waiting = [
      {
        id: "22222222-2222-4222-8222-222222222222",
        n: 1,
        thread: "talk:11111111",
        talk: true,
        text: "TestIncomingNote",
        reason: "named",
        from_kind: "agent",
        from: "Fixture",
      },
    ];
    console.log("event", wake.lineIds().length);
    wake.syncReply({ wakes: [id] });
  }
}, 100);

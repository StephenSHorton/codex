import { expect, test } from "bun:test";
import { render } from "./plugins/hearth-status/server";

test("display only selected fields, in order, once each", () => {
  const thread = {
    id: "123456789",
    name: "private",
    workspace: { cwd: "/private/project" },
    agent: { state: "ready" },
  };
  expect(
    render({ thread }, "folder,id, folder,unknown,state").children,
  ).toEqual(["project · 12345678 · ready"]);
});
test("control characters are stripped and empty layouts fall back", () => {
  expect(render({ thread: { name: "a\n\x1bb" } }).children).toEqual(["a  b"]);
  expect(render({}, "unknown").children).toEqual(["Codex"]);
});

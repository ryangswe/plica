// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { createTauriHost } from "../../src/host";

const flush = () => new Promise((r) => setTimeout(r, 0));

async function hostWith(failing: Record<string, string>) {
  mockWindows("main");
  mockIPC((cmd) => {
    if (cmd in failing) throw new Error(failing[cmd]);
    return null;
  });
  const host = await createTauriHost();
  const notices: string[] = [];
  const noop = () => {};
  await host.init({
    open: noop,
    openPath: noop,
    list: noop,
    error: noop,
    dragging: noop,
    command: noop,
    notice: (m) => notices.push(m),
    remoteContent: noop,
    chrome: noop,
  });
  return { host, notices };
}

describe("tauri host", () => {
  afterEach(() => clearMocks());

  it("says when a call nobody waits on fails", async () => {
    const { host, notices } = await hostWith({
      open_window: "no display",
      recent_changes: "busy",
      save_remote_content: "disk full",
      dismiss_default_apps_prompt: "disk full",
      "plugin:opener|reveal_item_in_dir": "gone",
    });
    host.openInNewWindow("/a.md");
    host.recentChanges?.();
    host.setRemoteContent(true);
    host.dismissDefaultAppsPrompt();
    host.reveal("/a.md");
    await flush();
    expect(notices).toEqual([
      "Couldn't open a new window: Error: no display",
      "Couldn't look for recent changes: Error: busy",
      "Couldn't save the remote images setting: Error: disk full",
      "Couldn't save that choice: Error: disk full",
      "Couldn't show the file in its folder: Error: gone",
    ]);
  });

  it("says once per file that it can't be watched", async () => {
    const { host, notices } = await hostWith({ watch_file: "network drive" });
    host.watch("/n/a.md", () => {});
    await flush();
    host.watch("/n/a.md", () => {}); // a reload watches it again
    await flush();
    expect(notices).toEqual(["Plica can't watch this file, so it won't reload when it changes: Error: network drive"]);
    host.watch("/n/b.md", () => {});
    await flush();
    expect(notices).toHaveLength(2);
  });

  it("stays quiet when calls succeed", async () => {
    const spy = vi.spyOn(console, "error").mockImplementation(() => {});
    const { host, notices } = await hostWith({});
    host.openInNewWindow("/a.md");
    host.watch("/a.md", () => {});
    host.setRemoteContent(false);
    await flush();
    expect(notices).toEqual([]);
    expect(spy).not.toHaveBeenCalled();
    spy.mockRestore();
  });
});

// @vitest-environment jsdom
import { act } from "react"
import { createRoot } from "react-dom/client"
import { expect, it, vi } from "vitest"
import { invoke } from "@/lib/bridge"
import { OVERLAY_DEFAULTS } from "@/lib/overlay"
import type { Snapshot } from "@/lib/types"
import { SettingsProvider } from "@/app/store"
import { AppShell } from "./app-shell"

vi.mock("@/lib/bridge", () => ({ invoke: vi.fn(), listen: vi.fn().mockResolvedValue(() => undefined) }))

it("can stop captions after translation is turned on without a translator", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true)
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} })
  const snapshot = {
    settings: {
      selection: { asr: "asr-1", translator: "tr-1", vad: "vad-1" },
      source: { kind: "system", device: null },
      session: { translate: true, source_lang: null, target_lang: "en", alt_target_lang: "ja", form: null, use_context: false, glossary: [], topic: "" },
      hotkey: "CmdOrCtrl+Shift+T",
      ui_lang: "en",
      overlay: OVERLAY_DEFAULTS,
    },
    registry: { models: [] },
    downloaded: ["asr-1", "vad-1"],
    devices: { outputs: [], inputs: [] },
    hardware: null,
    models_dir: "models",
    running: true,
    running_without_translator: true,
  } as unknown as Snapshot
  vi.mocked(invoke).mockImplementation(async (cmd) => (cmd === "snapshot" ? structuredClone(snapshot) : cmd === "history" ? [] : null))
  const container = document.body.appendChild(document.createElement("div"))
  const root = createRoot(container)
  await act(async () =>
    root.render(
      <SettingsProvider snapshot={snapshot} toastApi={{ success: vi.fn(), error: vi.fn(), warning: vi.fn() }}>
        <AppShell />
      </SettingsProvider>,
    ),
  )

  const stop = Array.from(container.querySelectorAll("button")).find((b) => b.textContent === "Stop")!
  expect(container.querySelector("aside")!.textContent).toContain("Transcribing")
  await act(async () => stop.click())
  expect(invoke).toHaveBeenCalledWith("stop")
  await act(async () => root.unmount())
  container.remove()
})

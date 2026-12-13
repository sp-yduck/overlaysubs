// @vitest-environment jsdom
import { act } from "react"
import { createRoot } from "react-dom/client"
import { expect, it, vi } from "vitest"
import { invoke } from "@/lib/bridge"
import type { Snapshot } from "@/lib/types"
import { SettingsProvider } from "./store"

vi.mock("@/lib/bridge", () => ({ invoke: vi.fn(), listen: vi.fn().mockResolvedValue(() => undefined) }))

const snapshot = {
  settings: { source: { kind: "system", device: null }, selection: null, ui_lang: "en", overlay: {}, browser_source_port: 1421 },
  terms_accepted: false,
  downloaded: [],
  running: false,
} as unknown as Snapshot

it("opens a link in the browser instead of navigating the window", async () => {
  ;(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true
  vi.mocked(invoke).mockImplementation(async (cmd) => (cmd === "snapshot" ? structuredClone(snapshot) : cmd === "history" ? [] : null))
  const container = document.body.appendChild(document.createElement("div"))
  const root = createRoot(container)
  const toast = { success: vi.fn(), error: vi.fn(), warning: vi.fn() }
  await act(async () =>
    root.render(
      <SettingsProvider snapshot={snapshot} toastApi={toast}>
        <span dangerouslySetInnerHTML={{ __html: '<a href="https://example.com/license" data-external><b>license</b></a>' }} />
      </SettingsProvider>,
    ),
  )

  const click = new MouseEvent("click", { bubbles: true, cancelable: true })
  container.querySelector("b")!.dispatchEvent(click)

  expect(click.defaultPrevented).toBe(true)
  expect(invoke).toHaveBeenCalledWith("open_url", { url: "https://example.com/license" })
  await act(async () => root.unmount())
  container.remove()
})

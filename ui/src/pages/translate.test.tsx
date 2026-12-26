// @vitest-environment jsdom
import { act } from "react"
import { createRoot } from "react-dom/client"
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import registry from "../../../models.json"
import { invoke } from "@/lib/bridge"
import { SOURCE_LANGS, TARGET_ONLY_LANGS } from "@/lib/i18n"
import type { SessionConfig, Settings, Snapshot } from "@/lib/types"
import { SettingsProvider } from "@/app/store"
import { TranslatePage } from "./translate"

vi.mock("@/lib/bridge", () => ({ invoke: vi.fn(), listen: vi.fn().mockResolvedValue(() => undefined) }))

const WHISPER = "whisper-large-v3-turbo"
const REAZON = "reazonspeech-k2-v2-int8"
const PARAKEET = "parakeet-ultra-int8"
const PLAMO = "plamo-3-translate-8b-q4_k_m"
const LFM2 = "lfm2-350m-enjp-mt-q8_0"

let container: HTMLDivElement
let root: ReturnType<typeof createRoot>

/** The page with the shipped models.json and these two models. */
async function render(asr: string, translator: string, session: Partial<SessionConfig> = {}, settings: Partial<Settings> = {}) {
  const snapshot = {
    settings: {
      selection: { asr, translator, vad: "silero-vad-v6.2.0" },
      source: { kind: "system", device: null },
      session: { source_lang: null, target_lang: "en", alt_target_lang: "ja", form: null, use_context: false, glossary: [], topic: "", ...session },
      ui_lang: "en",
      ...settings,
    },
    registry,
    downloaded: [],
    devices: { outputs: [], inputs: [] },
    platform: "windows",
  } as unknown as Snapshot
  vi.mocked(invoke).mockImplementation(async (cmd) => (cmd === "snapshot" ? snapshot : cmd === "history" ? [] : null))
  container = document.body.appendChild(document.createElement("div"))
  root = createRoot(container)
  await act(async () =>
    root.render(
      <SettingsProvider snapshot={snapshot} toastApi={{ success: vi.fn(), error: vi.fn(), warning: vi.fn() }}>
        <TranslatePage />
      </SettingsProvider>,
    ),
  )
}

const key = (el: Element, key: string) => act(async () => void el.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true })))
const picker = (label: string) => container.querySelector(`[role="combobox"][aria-label="${label}"]`)!

/** What the list named `label` offers. */
async function offered(label: string) {
  await key(picker(label), "ArrowDown")
  const options = Array.from(document.querySelectorAll('[role="option"]')).map((o) => o.textContent)
  await key(document.activeElement!, "Escape")
  return options
}

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true)
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} })
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: vi.fn() })
})

afterEach(async () => {
  await act(async () => root.unmount())
  container.remove()
  vi.restoreAllMocks()
})

const spoken = Object.values(SOURCE_LANGS)
const targets = Object.values(TARGET_ONLY_LANGS)
const but = (all: string[], lang: string) => all.filter((l) => l !== lang)

it.each([
  ["every language but Portuguese with PLaMo", WHISPER, PLAMO, {}, ["Auto-detect", ...but(spoken, "Português")], but(targets, "Português")],
  ["only the spoken language ReazonSpeech knows", REAZON, PLAMO, {}, ["日本語"], but(targets, "Português")],
  ["only the two languages LFM2 translates between", WHISPER, LFM2, {}, ["Auto-detect", "English", "日本語"], ["English", "日本語"]],
  ["every language in the cloud", REAZON, LFM2, { asr_backend: "cloud", translator_backend: "cloud" }, ["Auto-detect", ...spoken], targets],
] as const)("offers %s", async (_, asr, translator, settings, source, target) => {
  await render(asr, translator, {}, settings)
  expect(await offered("Spoken language")).toEqual(source)
  expect(await offered("Translate into")).toEqual(target)
  expect(await offered("If already in that language")).toEqual(target)
  expect(picker("Spoken language").textContent).toBe(source[0])
  expect(container.textContent).not.toContain("does not support")
})

it("keeps a language the models do not handle, and says which model", async () => {
  await render(REAZON, PLAMO, { source_lang: "en", target_lang: "pt" })
  expect(picker("Spoken language").textContent).toBe("English")
  expect(await offered("Spoken language")).toEqual(["English", "日本語"])
  expect(picker("Translate into").textContent).toBe("Português")
  expect(await offered("If already in that language")).not.toContain("Português")
  expect(container.textContent).toContain("ReazonSpeech k2 v2 (int8) does not support English")
  expect(container.textContent).toContain("PLaMo 3 Translate 8B (Q4_K_M) does not support Português")
})

it.each([
  ["Parakeet has not been told the language", PARAKEET, null, true],
  ["Parakeet has", PARAKEET, "de", false],
  ["ReazonSpeech knows only one", REAZON, null, false],
  ["Whisper detects it", WHISPER, null, false],
] as const)("asks for the spoken language only when nothing says it: %s", async (_, asr, source_lang, asks) => {
  await render(asr, PLAMO, { source_lang })
  expect(container.textContent!.includes("does not say which language it heard")).toBe(asks)
})

// @vitest-environment jsdom
import { act } from "react"
import { createRoot } from "react-dom/client"
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import registry from "../../../models.json"
import { invoke } from "@/lib/bridge"
import { COMMON_LANGS } from "@/lib/i18n"
import type { Entry, SessionConfig, Settings, Snapshot } from "@/lib/types"
import { SettingsProvider } from "@/app/store"
import { TranslatePage } from "./translate"

vi.mock("@/lib/bridge", () => ({ invoke: vi.fn(), listen: vi.fn().mockResolvedValue(() => undefined) }))

const WHISPER = "whisper-large-v3-turbo"
const REAZON = "reazonspeech-k2-v2-int8"
const PARAKEET = "parakeet-ultra-int8"
const PLAMO = "plamo-3-translate-8b-q4_k_m"
const HYMT = "hy-mt3-7b-q4_k_m"
const LFM2 = "lfm2-350m-enjp-mt-q8_0"

let container: HTMLDivElement
let root: ReturnType<typeof createRoot>

/** The page with the shipped models.json and these two models. */
async function render(asr: string, translator: string, session: Partial<SessionConfig> = {}, settings: Partial<Settings> = {}, rest: Partial<Snapshot> = {}, history: Entry[] = []) {
  const snapshot = {
    settings: {
      selection: { asr, translator, vad: "silero-vad-v6.2.0" },
      source: { kind: "system", device: null },
      session: { translate: true, source_lang: null, target_lang: "en", alt_target_lang: "ja", form: null, use_context: false, glossary: [], topic: "", ...session },
      ui_lang: "en",
      ...settings,
    },
    registry,
    downloaded: [],
    devices: { outputs: [], inputs: [] },
    platform: "windows",
    ...rest,
  } as unknown as Snapshot
  vi.mocked(invoke).mockImplementation(async (cmd) => (cmd === "snapshot" ? snapshot : cmd === "history" ? history : null))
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
/** The language shown as chosen, by its own name (the name in the UI language comes after it, hidden). */
const chosen = (label: string) => picker(label).querySelector('[data-slot="select-value"]')!.firstChild!.textContent

/** What the list named `label` offers: each language's own name, or that and its name in the UI language. */
async function offered(label: string, both = false) {
  await key(picker(label), "ArrowDown")
  const options = Array.from(document.querySelectorAll('[role="option"] [id]')).map((o) => (both ? Array.from(o.childNodes, (n) => n.textContent).join(" ") : o.firstChild!.textContent!))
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

const cloud = { asr_backend: "cloud", translator_backend: "cloud" } as const

/** How many languages each list offers, and some that are in it ("+") or not ("-"). */
it.each([
  ["what both Whisper and PLaMo know", WHISPER, PLAMO, {}, 51, "+فارسی +中文 -Português -粵語", 53, "+فارسی +中文（繁體） +中文（简体） +Cebuano -Português"],
  ["what both Whisper and Hy-MT3 know", WHISPER, HYMT, {}, 89, "+Português +粵語 +Norsk -Latina", 102, "+فارسی +Кыргызча -Latina"],
  ["no Cantonese with the Whisper models before large-v3", "whisper-small", HYMT, {}, 88, "+中文 +Jawa -粵語", 102, "+粵語"],
  ["the European languages Parakeet knows", PARAKEET, HYMT, {}, 25, "+Українська +Malti -日本語", 102, "+日本語"],
  ["only the spoken language ReazonSpeech knows", REAZON, PLAMO, {}, 1, "+日本語", 53, ""],
  ["only the two languages LFM2 translates between", WHISPER, LFM2, {}, 2, "+English +日本語", 2, "+English +日本語"],
  ["every language in the cloud", REAZON, LFM2, cloud, 100, "+Latina +粵語", 113, "+Latina +Gaeilge"],
] as const)("offers %s", async (_, asr, translator, settings, spokenCount, spoken, targetCount, targets) => {
  await render(asr, translator, {}, settings)
  for (const [label, count, examples] of [["Spoken language", spokenCount, spoken], ["Translate into", targetCount, targets], ["If already in that language", targetCount, targets]] as const) {
    const list = (await offered(label)).filter((l) => l !== "Auto-detect")
    expect(list.length, label).toBe(count)
    for (const e of examples.split(" ").filter(Boolean)) expect(list.includes(e.slice(1)), `${label}: ${e}`).toBe(e[0] === "+")
  }
  expect(chosen("Spoken language")).toBe(asr === REAZON && !("asr_backend" in settings) ? "日本語" : "Auto-detect")
  expect(container.textContent).not.toContain("does not support")
})

it("lists the common languages first and sorts the rest by name in the UI language", async () => {
  await render(WHISPER, PLAMO, {}, { ui_lang: "ja" })
  const list = await offered("訳す言語", true)
  const common = Object.keys(COMMON_LANGS).length // Portuguese is not one of PLaMo's, and there are two Chinese ones.
  expect(list.slice(0, 3)).toEqual(["English 英語", "日本語", "한국어 韓国語"])
  expect(list.slice(common, common + 3)).toEqual(["Azərbaycan アゼルバイジャン語", "Հայերեն アルメニア語", "O‘zbek ウズベク語"])
})

it("keeps a language the models do not handle, and says which model", async () => {
  await render(REAZON, PLAMO, { source_lang: "en", target_lang: "pt" })
  expect(chosen("Spoken language")).toBe("English")
  expect(await offered("Spoken language")).toEqual(["English", "日本語"])
  expect(chosen("Translate into")).toBe("Português")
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

const translation = () => container.querySelector<HTMLButtonElement>('[role="switch"][aria-label="Translation"]')!
const RESTART = "Takes effect after you stop and start again."

it("turns translation off, and with it the target languages and the translation model's limits", async () => {
  await render(WHISPER, LFM2, { target_lang: "pt" })
  expect(container.textContent).toContain("does not support Português")
  await act(async () => translation().click())
  const saved = vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "save_settings").at(-1)![1] as { settings: Settings }
  expect(saved.settings.session).toMatchObject({ translate: false, target_lang: "pt" })
  expect(container.textContent).toContain("without translating it")
  expect(container.textContent).not.toContain("does not support")
  expect([picker("Translate into"), picker("If already in that language")].every((el) => (el as HTMLButtonElement).disabled)).toBe(true)
  expect(await offered("Spoken language"), "auto-detect and all Whisper knows").toHaveLength(1 + 100)
})

it.each([
  ["started without a translator", { running: true, running_without_translator: true }, "Transcribing", true],
  ["started with one", { running: true }, "Translating", false],
] as const)("says when translation turned on waits for the next start: %s", async (_, rest, live, waits) => {
  await render(WHISPER, PLAMO, {}, {}, rest)
  expect(container.textContent!.includes(RESTART)).toBe(waits)
  expect(container.textContent).toContain(live)
})

it("lists a caption from while translation was off as what was said, once", async () => {
  await render(WHISPER, PLAMO, {}, {}, {}, [{ start_ms: 0, end_ms: 1000, lang: "ja", source: "こんにちは。", translation: null }])
  const lines = Array.from(container.querySelectorAll("li p")).map((p) => [p.getAttribute("lang"), p.textContent])
  expect(lines).toEqual([["ja", "こんにちは。"]])
})

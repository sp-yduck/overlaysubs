import { readFileSync } from "node:fs"
import { describe, expect, it } from "vitest"
import registry from "../../../models.json"
import { I18N, LANGS, TARGET_LANGS, translationLang } from "../../shared/i18n.js"

/**
 * The overlay and the settings window share one dictionary. A key that exists in one language but
 * not another falls back to the key itself at runtime, which is easy to miss in review; this test
 * makes the parity explicit.
 */
describe("shared strings", () => {
  const languages = Object.keys(I18N)
  const base = languages[0]

  it("ships the four languages the UI offers", () => {
    expect(languages.sort()).toEqual(["en", "ja", "zh-hans", "zh-hant"])
  })

  it.each(languages.filter((l) => l !== base))("has every %s key that %s has", (lang) => {
    const missing = Object.keys(I18N[base]).filter((key) => !(key in I18N[lang]))
    expect(missing, `missing in ${lang}`).toEqual([])
  })
})

describe("translationLang", () => {
  it("is the target, or the fallback when the speech is already in the target's language", () => {
    const session = { target_lang: "zh-hant", alt_target_lang: "ja" }
    expect(translationLang("en", session)).toBe("zh-hant")
    expect(translationLang("zh", session)).toBe("ja")
  })
})

describe("languages", () => {
  const read = (path: string) => readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8")
  const codes = Object.keys(TARGET_LANGS)

  it("are, for speech, the ones whisper.cpp knows", () => {
    const whisper = [...read("vendor/whisper-rs-sys/whisper.cpp/src/whisper.cpp").matchAll(/\{ "(\w+)",\s*\{ \d+,/g)].map((m) => m[1])
    expect(Object.keys(LANGS).sort()).toEqual(whisper.map((c) => (c === "jw" ? "jv" : c)).sort())
  })

  it("include every one a model lists", () => {
    for (const m of registry.models) {
      const offered = m.kind === "asr" ? Object.keys(LANGS) : ["zh", ...codes]
      expect(m.langs?.filter((c) => !offered.includes(c)) ?? [], m.id).toEqual([])
    }
  })

  it("all have an English name for the translation prompts", () => {
    const names = read("crates/core/src/chat.rs")
    expect(codes.filter((c) => !names.includes(`"${c}" => "`))).toEqual([])
  })

  it.each(["ui/public/overlay.html", "ui/src/index.css"])("are shown from right to left in %s when written so", (path) => {
    const rtl = codes.filter((c) => /Arab|Hebr/.test(new Intl.Locale(c).maximize().script!))
    expect([...read(path).matchAll(/:lang\(([\w-]+)\)/g)].map((m) => m[1]).sort()).toEqual(rtl.sort())
  })
})

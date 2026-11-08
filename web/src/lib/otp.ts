const KEY = /\b(?:codes?|verif(?:y|ication)|otp|one[- ]time|passcode|sign[- ]?in|log[- ]?in|2fa|two[- ]factor|authenticat\w*)\b|رمز|كود/gi
const NUM = /(?<![\d$€£.,:/+#-])(\d{3}[ -]\d{3}|\d{4,8})(?![\d%]|[.,:]\d)/g
const ALNUM = /\b(?:code|passcode|otp)\b\s*(?:is|:)?\s*([A-Z0-9]{3,4}-?[A-Z0-9]{3,4})\b/gi
const SCAN = 1500

export type Code = { shown: string; copy: string }

/** A one-time sign-in code, if this mail is plainly about one. */
export function findCode(subject: string | null | undefined, text: string): Code | null {
  const body = text.slice(0, SCAN).replace(/https?:\/\/\S+|\S+@\S+/g, ' ')
  const keys = [...body.matchAll(KEY)].map((m) => [m.index, m.index + m[0].length] as const)
  const inSubject = new RegExp(KEY.source, 'i').test(subject ?? '')
  if (!keys.length && !inSubject) return null

  const found: { shown: string; at: number; end: number }[] = []
  for (const m of body.matchAll(ALNUM)) {
    const c = m[1]
    const end = m.index + m[0].length
    if (/\d/.test(c) && /[A-Z]/.test(c) && c === c.toUpperCase()) found.push({ shown: c, at: end - c.length, end })
  }
  for (const m of body.matchAll(NUM)) {
    const c = m[1]
    if (/^(19|20)\d\d$/.test(c) && !/code\W{0,4}$/i.test(body.slice(Math.max(0, m.index - 12), m.index))) continue
    found.push({ shown: c, at: m.index, end: m.index + c.length })
  }

  let best: { shown: string; score: number } | null = null
  for (const f of found) {
    let score = Infinity
    for (const [a, b] of keys) {
      if (f.at >= b && f.at - b <= 60) score = Math.min(score, f.at - b)
      else if (f.end <= a && a - f.end <= 30) score = Math.min(score, 30 + a - f.end)
    }
    if (score < (best?.score ?? Infinity)) best = { shown: f.shown, score }
  }
  // "Your sign-in code" in the subject and a single number on its own in the body.
  if (!best && inSubject && found.length === 1) best = { shown: found[0].shown, score: 0 }
  return best ? { shown: best.shown, copy: best.shown.replace(/[ -]/g, '') } : null
}

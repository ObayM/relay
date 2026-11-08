import { describe, expect, it } from 'vitest'
import { findCode } from './otp'

const code = (s: string, t: string) => findCode(s, t)?.copy ?? null

describe('findCode', () => {
  it('finds the usual shapes', () => {
    expect(code('Your verification code', 'Your verification code is 482913. It expires in 10 minutes.')).toBe('482913')
    expect(code('Sign in to GitHub', 'Here is your sign-in code:\n\n  123-456\n\nIf this wasn’t you, ignore it.')).toBe('123456')
    expect(code('Security alert', '583 201 is your Instagram login code. Don’t share it.')).toBe('583201')
    expect(code('Your code', 'Use code K7P2QX to finish signing in.')).toBe('K7P2QX')
    expect(code('', 'رمز التحقق الخاص بك هو 7741')).toBe('7741')
  })

  it('takes a lone number when only the subject says it is a code', () => {
    expect(code('Your Slack confirmation code', 'Hi,\n\n  902 114\n\nThanks, Slack')).toBe('902114')
  })

  it('stays quiet on mail that is not about a code', () => {
    expect(code('Lunch?', 'Want to grab lunch at 1230 near building 4417?')).toBeNull()
    expect(code('Order shipped', 'Order #44120391 is on its way. Total $1299.')).toBeNull()
    expect(code('Invoice', 'Invoice 2026-114, due 2026-12-01. Call +20 1001234567.')).toBeNull()
    expect(code('Your login code', 'Codes 1234 and 5678 are both shown here for no reason, and also 9999')).not.toBeNull()
    expect(code('Sign in from a new device', 'We noticed a sign-in from Chrome on Windows in 2026 from 10.0.0.12.')).toBeNull()
  })

  it('ignores numbers in links and addresses', () => {
    expect(code('Verify your email', 'Click https://x.com/verify?t=99812233 to verify. Questions: help4412@x.com')).toBeNull()
  })
})

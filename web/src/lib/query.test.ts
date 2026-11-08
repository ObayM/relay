import { describe, expect, it } from 'vitest'
import { chips, formatToken, OPERATORS, parseDate, parseSize, parseSpan, removeToken, tokenize, type OpToken, type Token } from './query'

const shape = (q: string) =>
  tokenize(q).map((t) => {
    if (t.kind === 'op') return `${t.neg ? '-' : ''}${t.key}=${t.value}`
    if (t.kind === 'or') return 'OR'
    return `${t.kind}${t.neg ? '-' : ''}=${t.text}`
  })

describe('tokenize', () => {
  it('splits words', () => {
    expect(shape('invoice october')).toEqual(['word=invoice', 'word=october'])
    expect(shape('  spaced   out ')).toEqual(['word=spaced', 'word=out'])
    expect(shape('')).toEqual([])
  })

  it('reads phrases, including an unterminated one', () => {
    expect(shape('"see you sunday" ok')).toEqual(['phrase=see you sunday', 'word=ok'])
    expect(shape('"see you')).toEqual(['phrase=see you'])
  })

  it('reads negation on words, phrases and operators', () => {
    expect(shape('-newsletter')).toEqual(['word-=newsletter'])
    expect(shape('-"a b"')).toEqual(['phrase-=a b'])
    expect(shape('-from:ali')).toEqual(['-from=ali'])
    expect(shape('-')).toEqual(['word=-'])
    expect(shape('a-b')).toEqual(['word=a-b'])
  })

  it('reads OR only in capitals', () => {
    expect(shape('stripe OR paddle')).toEqual(['word=stripe', 'OR', 'word=paddle'])
    expect(shape('stripe or paddle')).toEqual(['word=stripe', 'word=or', 'word=paddle'])
    expect(shape('-OR')).toEqual(['word-=OR'])
  })

  it('reads every operator in the table', () => {
    for (const key of OPERATORS) expect(shape(`${key}:x`)).toEqual([`${key}=x`])
    expect(shape('from:@github.com')).toEqual(['from=@github.com'])
    expect(shape('larger:5M after:2026-01-01 newer_than:7d')).toEqual(['larger=5M', 'after=2026-01-01', 'newer_than=7d'])
  })

  it('reads quoted operator values', () => {
    expect(shape('subject:"pull request" is:unread')).toEqual(['subject=pull request', 'is=unread'])
    expect(shape('filename:"cv.pdf"')).toEqual(['filename=cv.pdf'])
    expect(shape('subject:"pull req')).toEqual(['subject=pull req'])
    expect(shape('-subject:"a b"')).toEqual(['-subject=a b'])
  })

  it('treats unknown keys as plain words', () => {
    expect(shape('foo:bar')).toEqual(['word=foo:bar'])
    expect(shape('http://x.com')).toEqual(['word=http://x.com'])
    expect(shape(':x')).toEqual(['word=:x'])
    expect(shape('subject')).toEqual(['word=subject'])
  })

  it('matches keys case-insensitively and keeps an empty value', () => {
    expect(shape('From:Ali')).toEqual(['from=Ali'])
    expect(shape('from:')).toEqual(['from='])
  })

  it('records offsets and the raw source', () => {
    const q = 'a -from:ali "x y" subject:"p q"'
    const t = tokenize(q)
    expect(t.map((x) => x.raw)).toEqual(['a', '-from:ali', '"x y"', 'subject:"p q"'])
    for (const x of t) expect(q.slice(x.start, x.end)).toBe(x.raw)
    const op = t[3] as OpToken
    expect(q.slice(op.valueStart, op.valueStart + 3)).toBe('p q')
    expect(op.quoted).toBe(true)
  })
})

describe('chips and rewriting', () => {
  it('chips skip words and empty values', () => {
    const t = tokenize('invoice from:ali is: -in:spam')
    expect(chips(t).map(formatToken)).toEqual(['from:ali', '-in:spam'])
  })

  it('formatToken quotes values with spaces', () => {
    const [t] = tokenize('subject:"pull request"') as OpToken[]
    expect(formatToken(t)).toBe('subject:"pull request"')
  })

  const remove = (q: string, i: number) => removeToken(q, tokenize(q)[i] as Token)

  it('removes a token and tidies spaces', () => {
    expect(remove('invoice from:ali is:unread', 1)).toBe('invoice is:unread')
    expect(remove('from:ali invoice', 0)).toBe('invoice')
    expect(remove('invoice from:ali', 1)).toBe('invoice')
    expect(remove('from:ali', 0)).toBe('')
  })

  it('leaves quoted phrases alone', () => {
    expect(remove('from:ali "a   b" x', 0)).toBe('"a   b" x')
    expect(remove('subject:"a  b" x', 0)).toBe('x')
  })
})

describe('value parsers', () => {
  it('parseSize', () => {
    expect(parseSize('5M')).toBe(5 * 1024 * 1024)
    expect(parseSize('500k')).toBe(500 * 1024)
    expect(parseSize('1.5g')).toBe(Math.round(1.5 * 1024 ** 3))
    expect(parseSize('2048')).toBe(2048)
    expect(parseSize('10mb')).toBe(10 * 1024 * 1024)
    expect(parseSize('big')).toBeNull()
    expect(parseSize('')).toBeNull()
  })

  it('parseDate returns local midnight and rejects impossible dates', () => {
    expect(parseDate('2026-01-31')).toBe(new Date(2026, 0, 31).getTime())
    expect(parseDate('2026/2/3')).toBe(new Date(2026, 1, 3).getTime())
    expect(parseDate('2026-02-30')).toBeNull()
    expect(parseDate('2026-13-01')).toBeNull()
    expect(parseDate('yesterday')).toBeNull()
  })

  it('parseSpan', () => {
    const day = 86_400_000
    expect(parseSpan('7d')).toBe(7 * day)
    expect(parseSpan('2w')).toBe(14 * day)
    expect(parseSpan('3m')).toBe(90 * day)
    expect(parseSpan('1y')).toBe(365 * day)
    expect(parseSpan('7')).toBeNull()
    expect(parseSpan('d')).toBeNull()
  })
})

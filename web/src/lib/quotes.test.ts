import { describe, expect, it } from 'vitest'
import { foldHtmlQuotes } from './quotes'

const SUMMARY = '<summary>•••</summary>'
const count = (s: string, needle: string) => s.split(needle).length - 1

describe('foldHtmlQuotes', () => {
  it('folds a Gmail quote wrapper including its attribution', () => {
    const html =
      '<div dir="ltr">Thanks!</div><br><div class="gmail_quote"><div dir="ltr" class="gmail_attr">On Fri, Nov 6, 2026 at 1:02 PM Ali &lt;ali@x.com&gt; wrote:<br></div><blockquote class="gmail_quote" style="margin:0">Original</blockquote></div>'
    const out = foldHtmlQuotes(html)
    expect(out).toBe(
      `<div dir="ltr">Thanks!</div><br><details class="rq">${SUMMARY}<div class="gmail_quote"><div dir="ltr" class="gmail_attr">On Fri, Nov 6, 2026 at 1:02 PM Ali &lt;ali@x.com&gt; wrote:<br></div><blockquote class="gmail_quote" style="margin:0">Original</blockquote></div></details>`,
    )
  })

  it('folds a trailing blockquote whose attribution sits outside it', () => {
    const html = '<p>Reply</p><div>On Fri, Nov 6, 2026 at 1:02 PM, Ali wrote:</div><blockquote>Quoted</blockquote>'
    expect(foldHtmlQuotes(html)).toBe(
      `<p>Reply</p><details class="rq">${SUMMARY}<div>On Fri, Nov 6, 2026 at 1:02 PM, Ali wrote:</div><blockquote>Quoted</blockquote></details>`,
    )
  })

  it('folds a trailing bare blockquote and keeps nested quotes inside one fold', () => {
    const out = foldHtmlQuotes('<p>Hi</p><blockquote>a<blockquote>b</blockquote>c</blockquote>')
    expect(count(out, '<details')).toBe(1)
    expect(out.startsWith('<p>Hi</p><details')).toBe(true)
    expect(out.endsWith('</blockquote></details>')).toBe(true)
  })

  it('leaves a blockquote in the middle of an article alone', () => {
    const html = '<p>Intro</p><blockquote>A pull quote</blockquote><p>Outro</p>'
    expect(foldHtmlQuotes(html)).toBe(html)
  })

  it('does not fold when nothing visible comes before the quote', () => {
    const html = '<style>p{color:red}</style><blockquote>only a quote</blockquote>'
    expect(foldHtmlQuotes(html)).toBe(html)
  })

  it('does not hide forwarded messages', () => {
    const html = '<p>FYI</p><div class="gmail_quote">---------- Forwarded message ---------<br>From: Ali</div>'
    expect(foldHtmlQuotes(html)).toBe(html)
  })

  it('folds several separate quotes and leaves unbalanced markup alone', () => {
    const two = '<p>a</p><div class="gmail_quote">one</div><p>b</p><div class="gmail_quote">two</div>'
    expect(count(foldHtmlQuotes(two), '<details')).toBe(2)
    const broken = '<p>a</p><blockquote>never closed'
    expect(foldHtmlQuotes(broken)).toBe(broken)
  })

  it('returns plain markup untouched', () => {
    expect(foldHtmlQuotes('<p>hello</p>')).toBe('<p>hello</p>')
  })
})

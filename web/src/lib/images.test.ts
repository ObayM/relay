import { describe, expect, it } from 'vitest'
import { addRule, blockRemoteImages, buildSrcdoc, hasRemoteImages, imagesAllowed } from './images'

const proxied = '/proxy/img/Zm9v-_9/aHR0cHM6Ly9jZG4uZXhhbXBsZS5jb20vYS5wbmc'
const sanitized =
  `<p>hi</p><img src="${proxied}" alt="a" width="100" height="50">` +
  `<div style="color:red;background:url(&quot;${proxied}&quot;) no-repeat">x</div>` +
  `<style>.b{background:url("${proxied}")}</style>` +
  `<table background="${proxied}"><tr><td>c</td></tr></table>` +
  '<img src="/api/v1/messages/7/parts/1.2" width="40" height="40">'

describe('image gating', () => {
  it('detects proxied images but not cid images', () => {
    expect(hasRemoteImages(sanitized)).toBe(true)
    expect(hasRemoteImages('<img src="/api/v1/messages/7/parts/1.2">')).toBe(false)
  })

  it('removes every proxy url from src, css and background attributes', () => {
    const out = blockRemoteImages(sanitized)
    expect(out).not.toContain('/proxy/img/')
    expect(out).toContain('alt="a" width="100" height="50"')
    expect(out.match(/data:image\/gif;base64,/g)).toHaveLength(4)
  })

  it('also catches srcset lists', () => {
    const out = blockRemoteImages(`<img srcset="${proxied} 1x, ${proxied.replace('Zm9v', 'YmFy')} 2x">`)
    expect(out).not.toContain('/proxy/img/')
  })

  it('keeps cid images intact', () => {
    expect(blockRemoteImages(sanitized)).toContain('src="/api/v1/messages/7/parts/1.2"')
  })

  it('leaves mail without remote images alone', () => {
    expect(blockRemoteImages('<p>plain</p>')).toBe('<p>plain</p>')
  })
})

describe('allow rules', () => {
  const rules = { addrs: ['ali@x.com'], domains: ['github.com'] }

  it('matches by address or domain, case-insensitively', () => {
    expect(imagesAllowed(rules, 'Ali@X.com')).toBe(true)
    expect(imagesAllowed(rules, 'noreply@github.com')).toBe(true)
    expect(imagesAllowed(rules, 'bob@x.com')).toBe(false)
    expect(imagesAllowed(rules, null)).toBe(false)
  })

  it('adds rules once', () => {
    const next = addRule(rules, 'domain', 'Example.com')
    expect(next.domains).toEqual(['github.com', 'example.com'])
    expect(addRule(next, 'domain', 'example.com')).toBe(next)
    expect(rules.domains).toEqual(['github.com'])
  })
})

describe('buildSrcdoc', () => {
  it('wraps the body in a light document with no script', () => {
    const doc = buildSrcdoc('<p>hi</p>')
    expect(doc.startsWith('<!doctype html>')).toBe(true)
    expect(doc).toContain('<body dir="auto"><p>hi</p></body>')
    expect(doc).not.toContain('<script')
  })
})

import { describe, expect, it } from 'vitest'
import { previewKind } from './preview'

const p = (mime: string, filename: string | null = null, size = 100) => ({ mime, filename, size })

describe('previewKind', () => {
  it('sorts attachments into viewers', () => {
    expect(previewKind(p('image/png'))).toBe('image')
    expect(previewKind(p('image/svg+xml', 'logo.svg'))).toBe('none')
    expect(previewKind(p('application/pdf'))).toBe('pdf')
    expect(previewKind(p('application/octet-stream', 'Invoice.PDF'))).toBe('pdf')
    expect(previewKind(p('text/csv', 'a.csv'))).toBe('text')
    expect(previewKind(p('application/octet-stream', 'main.rs'))).toBe('text')
    expect(previewKind(p('text/html', 'page.html'))).toBe('text')
    expect(previewKind(p('text/plain', 'huge.log', 5_000_000))).toBe('none')
    expect(previewKind(p('application/zip', 'a.zip'))).toBe('none')
  })
})

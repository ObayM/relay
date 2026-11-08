import { describe, expect, it } from 'vitest'
import { linkify, splitPlainQuotes } from './plain'

describe('splitPlainQuotes', () => {
  it('folds a quoted tail with its attribution line', () => {
    const text = 'Sounds good!\n\nOn Fri, Nov 6, 2026 at 1:02 PM Ali <ali@x.com> wrote:\n> Can we meet?\n> \n> Thanks\n\n-- \nme'
    const blocks = splitPlainQuotes(text)
    expect(blocks.map((b) => b.quote)).toEqual([false, true, false])
    expect(blocks[0].text.trim()).toBe('Sounds good!')
    expect(blocks[1].text).toBe('On Fri, Nov 6, 2026 at 1:02 PM Ali <ali@x.com> wrote:\nCan we meet?\n\nThanks')
    expect(blocks[2].text).toContain('me')
  })

  it('handles an attribution wrapped over two lines', () => {
    const blocks = splitPlainQuotes('Reply\nOn Fri, Nov 6, 2026 at 1:02 PM Ali\n<ali@x.com> wrote:\n> hey')
    expect(blocks.map((b) => b.quote)).toEqual([false, true])
    expect(blocks[1].text.split('\n')).toEqual(['On Fri, Nov 6, 2026 at 1:02 PM Ali', '<ali@x.com> wrote:', 'hey'])
  })

  it('keeps blank lines between quoted lines inside the quote', () => {
    const blocks = splitPlainQuotes('Hi\n> a\n\n> b\nbye')
    expect(blocks.map((b) => b.quote)).toEqual([false, true, false])
    expect(blocks[1].text).toBe('a\n\nb')
  })

  it('does not fold a message that is only a quote', () => {
    expect(splitPlainQuotes('> hi\n> there')).toEqual([{ quote: false, text: '> hi\n> there' }])
  })

  it('leaves text without quotes as one block', () => {
    expect(splitPlainQuotes('one\ntwo')).toEqual([{ quote: false, text: 'one\ntwo' }])
  })

  it('does not treat an On line without a quote as an attribution', () => {
    const blocks = splitPlainQuotes('On the other hand, he wrote:\nnothing quoted')
    expect(blocks.every((b) => !b.quote)).toBe(true)
  })
})

describe('linkify', () => {
  it('splits text around urls and trims trailing punctuation', () => {
    expect(linkify('see https://a.com/x?y=1, and (https://b.com/p_(q)).')).toEqual([
      { text: 'see ' },
      { text: 'https://a.com/x?y=1', href: 'https://a.com/x?y=1' },
      { text: ', and (' },
      { text: 'https://b.com/p_(q)', href: 'https://b.com/p_(q)' },
      { text: ').' },
    ])
  })
  it('returns plain text as one segment', () => {
    expect(linkify('nothing here')).toEqual([{ text: 'nothing here' }])
  })

  it('links email addresses as mailto', () => {
    expect(linkify('write to ali.h+x@mail.example.com.')).toEqual([
      { text: 'write to ' },
      { text: 'ali.h+x@mail.example.com', href: 'mailto:ali.h+x@mail.example.com' },
      { text: '.' },
    ])
    expect(linkify('https://a.com/u@b.com')[0]).toEqual({ text: 'https://a.com/u@b.com', href: 'https://a.com/u@b.com' })
  })
})

import { describe, expect, it } from 'vitest'
import { swipe } from './swipe'

describe('swipe', () => {
  it('reports a horizontal drag and its end', () => {
    const moves: number[] = []
    let ended: number | null = null
    const s = swipe((d) => moves.push(d), (d) => (ended = d))
    s.start(100, 100)
    s.move(105, 102)
    s.move(60, 104)
    s.move(10, 106)
    s.end()
    expect(moves).toEqual([-40, -90])
    expect(ended).toBe(-90)
  })

  it('ignores a vertical scroll', () => {
    let ended = false
    const s = swipe(() => {}, () => (ended = true))
    s.start(100, 100)
    s.move(102, 130)
    s.move(40, 140)
    s.end()
    expect(ended).toBe(false)
  })
})

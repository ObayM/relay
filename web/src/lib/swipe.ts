export const SWIPE_STEP = 80
const SLOP = 12

/** Horizontal swipe from touch points; gives up as soon as the gesture looks like a vertical scroll. */
export function swipe(onMove: (dx: number) => void, onEnd: (dx: number) => void) {
  let from: { x: number; y: number } | null = null
  let horizontal = false
  let dx = 0
  return {
    start(x: number, y: number) {
      from = { x, y }
      horizontal = false
      dx = 0
    },
    move(x: number, y: number) {
      if (!from) return
      const mx = x - from.x
      const my = y - from.y
      if (!horizontal) {
        if (Math.abs(my) > SLOP && Math.abs(my) >= Math.abs(mx)) {
          from = null
          return
        }
        if (Math.abs(mx) < SLOP) return
        horizontal = true
      }
      dx = mx
      onMove(dx)
    },
    end() {
      if (from && horizontal) onEnd(dx)
      from = null
      horizontal = false
    },
  }
}

export type FrameTouch = { kind: 'start' | 'move' | 'end'; x: number; y: number }

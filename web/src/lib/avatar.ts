const HUES = [12, 38, 72, 142, 172, 198, 222, 262, 292, 328]

export function avatarHue(key: string): number {
  let h = 0
  for (let i = 0; i < key.length; i++) h = (h * 31 + key.charCodeAt(i)) | 0
  return HUES[Math.abs(h) % HUES.length]
}

export function initials(name: string | null | undefined, addr: string): string {
  const words = (name || '').replace(/["'(),<>]/g, ' ').trim().split(/\s+/).filter(Boolean)
  if (words.length >= 2) return (words[0][0] + words[words.length - 1][0]).toUpperCase()
  if (words.length === 1) return words[0][0].toUpperCase()
  return (addr[0] || '?').toUpperCase()
}

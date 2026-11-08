import type { Part } from './proto'

export type PreviewKind = 'image' | 'pdf' | 'text' | 'none'

export const TEXT_LIMIT = 1024 * 1024

const TEXT_EXT = /\.(txt|log|csv|tsv|md|json|xml|ya?ml|toml|ini|cfg|conf|ics|vcf|sql|sh|py|rs|go|js|ts|jsx|tsx|c|h|cpp|java|kt|rb|php|css|html?|diff|patch)$/i
const TEXT_MIME = /^(text\/|application\/(json|xml|javascript|x-sh|x-yaml|yaml|toml|sql|x-patch))/

export function previewKind(p: Pick<Part, 'mime' | 'filename' | 'size'>): PreviewKind {
  const mime = p.mime.toLowerCase()
  const name = p.filename ?? ''
  if (mime.startsWith('image/') && mime !== 'image/svg+xml') return 'image'
  if (mime === 'application/pdf' || /\.pdf$/i.test(name)) return 'pdf'
  if ((TEXT_MIME.test(mime) || TEXT_EXT.test(name)) && (p.size ?? 0) <= TEXT_LIMIT) return 'text'
  return 'none'
}

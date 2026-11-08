import { Editor, Extension, mergeAttributes, Node } from '@tiptap/core'
import StarterKit from '@tiptap/starter-kit'

const SAFE_IMG = /^\/(?:api\/v1\/(?:uploads|messages)\/|proxy\/img\/)/

export interface EditorHooks {
  onChange: () => void
  onLink: () => void
  onFiles: (files: File[]) => void
  onSlashKey: (e: KeyboardEvent) => boolean
}

const Img = Node.create({
  name: 'image',
  group: 'inline',
  inline: true,
  draggable: true,
  addAttributes() {
    return { src: { default: null }, alt: { default: null } }
  },
  parseHTML() {
    return [
      {
        tag: 'img[src]',
        getAttrs: (el) => (SAFE_IMG.test((el as HTMLElement).getAttribute('src') ?? '') ? null : false),
      },
    ]
  },
  renderHTML({ HTMLAttributes }) {
    return ['img', mergeAttributes(HTMLAttributes)]
  },
})

function cleanPasted(html: string): string {
  const doc = new DOMParser().parseFromString(html, 'text/html')
  doc.querySelectorAll('style, script, meta, link, title').forEach((n) => n.remove())
  // Google Docs wraps everything in <b style="font-weight:normal">
  doc.querySelectorAll('b[style*="font-weight:normal"], b[style*="font-weight: normal"]').forEach((b) => b.replaceWith(...b.childNodes))
  return doc.body.innerHTML
}

export function createEditor(element: HTMLElement, html: string, hooks: EditorHooks): Editor {
  const keys = Extension.create({
    name: 'relayKeys',
    addKeyboardShortcuts() {
      return {
        'Mod-k': () => {
          hooks.onLink()
          return true
        },
      }
    },
  })

  return new Editor({
    element,
    content: html,
    extensions: [
      StarterKit.configure({
        heading: { levels: [1, 2, 3] },
        link: { openOnClick: false, defaultProtocol: 'https' },
      }),
      Img,
      keys,
    ],
    editorProps: {
      attributes: { class: 'pm', spellcheck: 'true', role: 'textbox', 'aria-multiline': 'true', 'aria-label': 'Message body' },
      transformPastedHTML: cleanPasted,
      handleKeyDown: (_view, e) => hooks.onSlashKey(e),
      handlePaste: (_view, e) => {
        const files = [...(e.clipboardData?.files ?? [])]
        if (!files.length || e.clipboardData?.getData('text/plain').trim()) return false
        hooks.onFiles(files)
        return true
      },
      handleDrop: (_view, e) => !!e.dataTransfer?.files.length,
    },
    onUpdate: hooks.onChange,
  })
}

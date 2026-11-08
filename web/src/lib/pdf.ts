import { getDocument, GlobalWorkerOptions, type PDFDocumentLoadingTask, type PDFDocumentProxy } from 'pdfjs-dist'
import workerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url'

GlobalWorkerOptions.workerSrc = workerUrl

export type { PDFDocumentLoadingTask, PDFDocumentProxy }

/** `destroy()` on the task stops the download and the worker. */
export function openPdf(url: string): PDFDocumentLoadingTask {
  return getDocument({ url, withCredentials: true, enableXfa: false, standardFontDataUrl: '/assets/pdf-fonts/' })
}

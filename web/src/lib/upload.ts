import type { Upload } from './proto'
import { redirectToLogin } from './store'

export interface UploadJob {
  result: Promise<Upload>
  abort: () => void
}

export function uploadFile(file: File, onProgress: (fraction: number) => void): UploadJob {
  const xhr = new XMLHttpRequest()
  const result = new Promise<Upload>((resolve, reject) => {
    xhr.open('POST', '/api/v1/uploads')
    xhr.setRequestHeader('X-Relay', '1')
    xhr.setRequestHeader('X-Requested-With', 'XMLHttpRequest')
    xhr.upload.onprogress = (e) => e.lengthComputable && onProgress(e.loaded / e.total)
    xhr.onload = () => {
      if (xhr.status === 401) redirectToLogin()
      if (xhr.status >= 200 && xhr.status < 300) {
        try {
          resolve(JSON.parse(xhr.responseText) as Upload)
          return
        } catch {}
      }
      let msg = `Upload failed (${xhr.status})`
      try {
        msg = JSON.parse(xhr.responseText)?.error?.message ?? msg
      } catch {}
      reject(new Error(msg))
    }
    xhr.onerror = () => reject(new Error('Upload failed: network error'))
    xhr.onabort = () => reject(new Error('Cancelled'))
    const form = new FormData()
    form.append('file', file, file.name)
    xhr.send(form)
  })
  return { result, abort: () => xhr.abort() }
}

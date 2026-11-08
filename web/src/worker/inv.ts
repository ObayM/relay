import type { Invalidation } from '../lib/types'

export class Inv {
  tables = new Set<string>()
  threadIds = new Set<number>()
  folderIds = new Set<number>()

  table(...t: string[]) {
    for (const x of t) this.tables.add(x)
  }
  thread(id: number | null | undefined) {
    if (id != null) this.threadIds.add(id)
  }
  folder(id: number | null | undefined) {
    if (id != null) this.folderIds.add(id)
  }
  out(): Invalidation {
    return { tables: [...this.tables], threadIds: [...this.threadIds], folderIds: [...this.folderIds] }
  }
}

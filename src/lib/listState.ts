// Search text + selection per (session, stack depth), so going back to a list
// after a pushed view restores where the user was. Cleared when a session ends.
export const listState = new Map<string, { query: string; selected: number }>()

export function clearListState() {
  listState.clear()
}

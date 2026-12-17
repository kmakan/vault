// Singleton-владелец заметок (ADR-004): App и features/notes.js читают один экземпляр.
// Чистый notes-store.js остаётся без импортов и тестируется смоуком.
import { createNotesStore } from './features/notes-store.js';
export const notesStore = createNotesStore();

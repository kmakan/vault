// Feature module: заметки для себя (открытие чата, перетаскивание).
//
// ADR-005 W3 (`t_b1bdbb99`), партия 6: логика уехала из App.vue. Хранилище —
// у владельца заметок (notes-store), открытый чат — у chatStore, drag-состояние
// — у владельца форм (uiStore).
import { chatStore } from '../chat-state.js';
import { sessionStore } from '../session-state.js';
import { uiStore } from '../ui-store.js';
import { chatComposer as chatOwner } from '../chat-runtime.js';
import { notesStore } from '../notes-runtime.js';
import { openMobileChat, scrollToBottom } from '../chat-scroll.js';

const email = () => sessionStore.getCurrentEmail();
export function loadNotes() { return notesStore.load(email()); }
export function saveNotes(list) { return notesStore.save(email(), list); }

// Открыть чат заметок.
export function selectNotes() {
  chatOwner.set(loadNotes());
  chatOwner.bumpLoadSeq();
  chatStore.setActiveChat('__notes__');
  chatStore.setActiveChatType('chat');
  chatStore.setCurrentGroup(null);
  openMobileChat();
  scrollToBottom(true);
}

// Начало перетаскивания заметки.
export function onNoteDragStart(e, msg) {
  uiStore.setFormField('draggedNoteId', msg.id);
  e.dataTransfer.effectAllowed = 'move';
  e.dataTransfer.setData('text/plain', msg.id);
}

// Поверх другой заметки: вычисляем позицию вставки (до/после).
export function onNoteDragOver(e, msg) {
  e.preventDefault();
  e.dataTransfer.dropEffect = 'move';
  const dragged = uiStore.getFormField('draggedNoteId');
  if (!dragged || msg.id === dragged) {
    uiStore.setFormField('dragOverNoteId', null);
    uiStore.setFormField('dragOverPos', null);
    return;
  }
  const rect = e.currentTarget.getBoundingClientRect();
  uiStore.setFormField('dragOverNoteId', msg.id);
  uiStore.setFormField('dragOverPos', (e.clientY - rect.top) < rect.height / 2 ? 'before' : 'after');
}

// Уход курсора: снимаем подсветку цели.
export function onNoteDragLeave(e, msg) {
  if (uiStore.getFormField('dragOverNoteId') === msg.id) {
    uiStore.setFormField('dragOverNoteId', null);
    uiStore.setFormField('dragOverPos', null);
  }
}

// Бросок: переставляем заметку в списке и сохраняем.
export function onNoteDrop(e, msg) {
  e.preventDefault();
  const id = uiStore.getFormField('draggedNoteId') || e.dataTransfer.getData('text/plain');
  uiStore.setFormField('draggedNoteId', null);
  const overId = uiStore.getFormField('dragOverNoteId');
  const pos = uiStore.getFormField('dragOverPos');
  uiStore.setFormField('dragOverNoteId', null);
  uiStore.setFormField('dragOverPos', null);
  if (!id || !overId || id === overId) return;
  const list = loadNotes();
  const from = list.findIndex(n => n.id === id);
  if (from < 0) return;
  const [moved] = list.splice(from, 1);
  const to = list.findIndex(n => n.id === overId);
  if (to < 0) { list.splice(from, 0, moved); return; }
  list.splice(pos === 'after' ? to + 1 : to, 0, moved);
  if (saveNotes(list)) chatOwner.set(list);
}

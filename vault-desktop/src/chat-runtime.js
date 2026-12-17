// Runtime-оболочка владельца чата: реактивный singleton для всего приложения.
// Сам chat-store.js остаётся чистым (ноль импортов — гейт владельца), а Vue-
// реактивность навешивается здесь; фичи (drafts, send…) читают один объект,
// не получая его через props/deps из App.vue.
import { reactive } from 'vue';
import { createChatStore } from './chat-store.js';

export const chatComposer = reactive(createChatStore());

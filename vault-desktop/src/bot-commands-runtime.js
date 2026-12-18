// Runtime-владелец подсказок команд бота (текущий чат).
import { reactive } from 'vue';

export const botCmdHintsState = reactive({ hints: [] });

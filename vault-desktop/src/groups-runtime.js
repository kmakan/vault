// Runtime-оболочка владельца групп: реактивный singleton для приложения.
// createGroupsStore остаётся чистым (без импортов), а Vue-реактивность — здесь;
// фичи (group-avatars и др.) читают один объект, не получая его через deps.
import { reactive } from 'vue';
import { createGroupsStore } from './features/groups-store.js';

export const groupsStore = reactive(createGroupsStore());

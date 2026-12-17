// B2: кнопки бота в переписке — конверты `bot_ui` и `bot_callback`.
//
// Логика — в ядре Rust (`vault_client::vault::bot_ui`): сколько кнопок
// допускается, какой длины подпись и данные, годится ли идентификатор. Здесь
// только вызовы моста и подготовка данных. Ни одно правило не дублируется в JS:
// иначе фронт и ядро разойдутся, и «кнопка нажата» станет делом вкуса.
//
// Отличие от Telegram: у нас нет сервера, которому бот может отдать callback.
// Нажатие — обычное E2E-сообщение от пользователя боту, поэтому оно собирается
// тем же путём, что и любое исходящее, с типом конверта `bot_callback`.
import { invoke } from '@tauri-apps/api/core';
import api from '../api.js';
import crypto from '../crypto.js';

/** Тип конверта: сообщение бота с кнопками. */
export const BOT_UI_TYPE = 'bot_ui';
/** Тип конверта: нажатие кнопки пользователем. */
export const BOT_CALLBACK_TYPE = 'bot_callback';

/** Больше 12 кнопок в сообщении не бывает — совпадает с ядром. */
export const MAX_BUTTONS = 12;
/** Подпись кнопки, символов. */
export const MAX_LABEL_CHARS = 40;

/**
 * Разобрать текст конверта `bot_ui`.
 * @returns {Promise<{text: string, buttons: Array<{id: string, label: string, data: string}>}|null>}
 *          `null` — конверт не принят ядром (показываем отказ, а не битые кнопки).
 */
export async function parseBotUi(text) {
  try {
    return await invoke('vault_bot_ui_parse', { text: String(text ?? '') });
  } catch (e) {
    return null;
  }
}

/**
 * Собрать текст конверта `bot_callback` для нажатой кнопки.
 * @param {{id: string, data?: string, msgId?: string}} btn
 * @returns {Promise<string>} JSON для текста конверта
 */
export async function buildBotCallback({ id, data = '', msgId = '' }) {
  return invoke('vault_bot_callback_build', {
    id: String(id ?? ''),
    data: String(data ?? ''),
    msgId: String(msgId ?? ''),
  });
}

/**
 * Отправить нажатие кнопки боту. Транспорт — тот же, что у прочих управляющих
 * конвертов (реакция/голос): 1-на-1 через `api.sendReaction`, группа — через
 * `api.sendGroupReact`. Своё сообщение в историю не пишем: это сигнал боту,
 * а не реплика в чате (иначе кнопка засоряет переписку).
 * @returns {Promise<boolean>} `true` — нажатие ушло
 */
export async function sendBotCallback({
  id, data = '', msgId = '',
  activeChat, activeChatType, currentGroup, groupKeys, peerKeys, peerPqKeys,
}) {
  const text = await buildBotCallback({ id, data, msgId });
  if (activeChatType === 'group' && currentGroup) {
    const groupKey = (groupKeys || {})[currentGroup.id];
    if (!groupKey) throw new Error('bot.no_group_key');
    const content = await crypto.encryptWithGroupKey(text, groupKey);
    await api.sendGroupReact(currentGroup.id, content);
    return true;
  }
  const peerKey = (peerKeys || {})[activeChat];
  if (!peerKey) throw new Error('bot.no_peer_key');
  crypto.setPeerPublicKey(peerKey, peerPqKeys && (peerPqKeys || {})[activeChat]);
  const content = await crypto.encryptVault(text);
  await api.sendReaction(activeChat, content);
  return true;
}

/** Тип конверта относится к ботовым сообщениям (кнопки или нажатие). */
export function isBotMessageType(msgType) {
  return msgType === BOT_UI_TYPE || msgType === BOT_CALLBACK_TYPE;
}

// ── Нажатие кнопки бота из сообщения (вынесено из App.vue) ──
export async function onBotCallback({ msg, button, deps }) {
  if (!msg || !button) return false;
  if (msg.botUiBusy) return false;
  msg.botUiBusy = true;
  try {
    await sendBotCallback({
      id: button.id,
      data: button.data || '',
      msgId: msg.mid || msg.id || '',
      activeChat: deps.activeChat(),
      activeChatType: deps.activeChatType(),
      currentGroup: deps.currentGroup(),
      groupKeys: deps.groupKeys(),
      peerKeys: deps.peerKeys(),
      peerPqKeys: deps.peerPqKeys(),
    });
    return true;
  } catch (e) {
    console.error('[bot-ui] callback failed:', e);
    const code = (e && e.message) || '';
    deps.toast(
      code === 'bot.no_peer_key' ? deps.t('bot_ui_no_key') : deps.t('bot_ui_send_failed'),
      4000,
    );
    return false;
  } finally {
    msg.botUiBusy = false;
  }
}

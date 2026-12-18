// Сервис аватаров (root-примитив): локальный кэш + необязательная синхронизация.
// Компоненты не импортируют api напрямую — только этот адаптер.
import api from './api.js';

export async function getStoredAvatar(email) {
  return api.getAvatar(email);
}

export async function saveAvatar(email, dataUrl) {
  await api.setAvatar(email, dataUrl);
  try {
    await api.uploadAvatar(email, dataUrl);
  } catch (err) {
    console.warn('Avatar sync to server failed:', err);
  }
}

export async function removeAvatar(email) {
  await api.removeAvatar(email);
  try {
    await api.deleteAvatar(email);
  } catch (err) {
    console.warn('Avatar delete on server failed:', err);
  }
}

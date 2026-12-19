#!/usr/bin/env node
// Гейт контроллера раздела видео Sfera: список/плеер/inbox только через api.
import { createVideoSectionController } from '../../src/ui/video-section.js';

function fail(msg) { console.error('FAIL: ' + msg); process.exit(1); }
function check(cond, msg) { if (!cond) fail(msg); }

const calls = [];
const api = {
  t: (key) => key,
  videoList: async () => {
    calls.push('list');
    return [{ video_id: 'v1', title: 'Clip', duration_ms: 1500, width: 640, height: 360, visibility: 'public' }];
  },
  videoInbox: async () => {
    calls.push('inbox');
    return [{ grant_id: 'g1', title: 'Gift', duration_ms: 2500, visibility: 'selected' }];
  },
  videoPlay: async (id) => {
    calls.push('play:' + id);
    return { video_id: id, title: 'Clip', url: 'sfera-media://localhost/video/v1/b1' };
  },
};

const ctrl = createVideoSectionController({ api });
await ctrl.loadAll();
check(calls.includes('list') && calls.includes('inbox'), 'loadAll вызывает оба списка');
check(ctrl.videos.value.length === 1 && ctrl.videos.value[0].video_id === 'v1', 'видео из Rust в списке');
check(ctrl.inbox.value.length === 1 && ctrl.inbox.value[0].grant_id === 'g1', 'inbox из Rust в списке');
check(ctrl.visibilityKey('public') === 'video_visibility_public', 'ключ локали видимости');
check(ctrl.seconds(1500) === 2, 'секунды из миллисекунд');

await ctrl.play('v1');
check(calls.includes('play:v1'), 'play вызывает videoPlay');
check(ctrl.playing.value?.url === 'sfera-media://localhost/video/v1/b1', 'URL плеера от Rust');
check(ctrl.busy.value === false, 'busy сбрасывается');

ctrl.closePlayer();
check(ctrl.playing.value === null, 'closePlayer закрывает плеер');

const bad = createVideoSectionController({
  api: {
    t: (k) => k,
    videoList: async () => { throw new Error('down'); },
    videoInbox: async () => [],
    videoPlay: async () => { throw new Error('nope'); },
  },
});
await bad.loadAll();
check(bad.status.value.includes('video_load_fail'), 'ошибка списка показывается через локаль');
await bad.play('v1');
check(bad.status.value.includes('video_play_fail'), 'ошибка плеера показывается через локаль');

console.log('video: ok');

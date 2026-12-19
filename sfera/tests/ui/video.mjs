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

let published = null;
api.videoPublishFromLibrary = async (blobId, title, visibility) => {
  calls.push('publish');
  published = { blobId, title, visibility };
  return { v: 1, video_id: 'v2', title };
};
const state = { library: [{ blob_id: 'b-video', kind: 'Video' }, { blob_id: 'b-image', kind: 'Image' }] };
const ctrl = createVideoSectionController({ api, state });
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

check(ctrl.libraryVideos.value.length === 1 && ctrl.libraryVideos.value[0].blob_id === 'b-video', 'в форме только видео из библиотеки');
ctrl.selectedBlobId.value = 'b-video';
ctrl.title.value = 'Новый ролик';
ctrl.visibility.value = 'public';
const pub = await ctrl.publishFromLibrary();
check(pub?.video_id === 'v2', 'publishFromLibrary возвращает DTO');
check(published.blobId === 'b-video' && published.title === 'Новый ролик' && published.visibility === 'public', 'аргументы публикации переданы');
check(calls.filter((x) => x === 'list').length >= 2, 'список видео перезагружен после публикации');
ctrl.selectedBlobId.value = '';
await ctrl.publishFromLibrary();
check(ctrl.status.value.includes('video_publish_fail'), 'без файла публикация не уходит');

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

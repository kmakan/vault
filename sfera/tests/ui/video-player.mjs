import { createVideoPlayerController } from '../../src/ui/video-player.js';
import { ref } from 'vue';
let failed = 0;
function check(ok, name) { if (!ok) { console.error('FAIL:', name); failed += 1; } else console.log('ok:', name); }
const t = (k) => k;
const api = {
  t,
  videoPositionSet: async (id, ms) => { calls.push(['pos', id, ms]); return { v: 1, video_id: id, position_ms: ms }; },
  videoViewComplete: async (id) => { calls.push(['done', id]); return { v: 1, video_id: id, completions: 1 }; },
};
const calls = [];
const playing = ref({ video_id: 'v1', start_ms: 1200 });
const ctrl = createVideoPlayerController({ api, playing: () => playing.value });
ctrl.onError();
check(ctrl.playerError.value.includes('video_play_error'), 'ошибка плеера показана');
ctrl.reset();
check(ctrl.playerError.value === '', 'ошибка плеера сброшена');
const el = { duration: 10, currentTime: 0 };
ctrl.seekStart({ target: el });
check(Math.abs(el.currentTime - 1.2) < 0.001, 'перемотка на сохранённую позицию');
el.currentTime = 4.5;
await ctrl.savePosition({ target: el });
check(calls.length === 1 && calls[0][0] === 'pos' && calls[0][1] === 'v1' && calls[0][2] === 4500, 'позиция сохранена');
calls.length = 0;
await ctrl.onEnded({ target: el });
check(calls.length === 2 && calls[1][0] === 'done' && calls[1][1] === 'v1', 'досмотр отмечен в Rust');
if (failed) { console.error('video-player: FAIL', failed); process.exit(1); }
console.log('video-player: ok');

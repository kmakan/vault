// Sfera UI: MSE-плеер эфира. Только SourceBuffer и буфер: ключи, права и
// расшифровка — в Rust; плеер получает готовые fMP4-байты через sfera-live://.
// Модуль пригоден для node-проверки: компоненты окружения (MediaSource, video,
// fetchBytes) передаются снаружи.

export const LIVE_SCHEME = 'sfera-live';

export function livePartUrl(liveId, part) {
  return `${LIVE_SCHEME}://localhost/live/${liveId}/${part}`;
}

export function createLivePlayer(options) {
  const {
    liveId,
    video,
    MediaSourceCtor = globalThis.MediaSource,
    createObjectUrl = (source) => URL.createObjectURL(source),
    revokeObjectUrl = (url) => URL.revokeObjectURL(url),
    fetchBytes,
    mime = 'video/mp4; codecs="avc1.42E01E,mp4a.40.2"',
    maxBufferSegments = 4,
    onState = () => {},
  } = options || {};
  if (!liveId || !video || !MediaSourceCtor || typeof fetchBytes !== 'function') {
    throw new Error('live player: liveId, video, MediaSource, fetchBytes required');
  }

  let source = null;
  let sourceBuffer = null;
  let objectUrl = '';
  const appended = new Set();
  let initLoaded = false;
  const queue = [];
  let flushWaiters = [];

  function drainQueue() {
    if (!sourceBuffer || sourceBuffer.updating) return;
    if (!queue.length) {
      const waiters = flushWaiters;
      flushWaiters = [];
      for (const resolve of waiters) resolve();
      return;
    }
    const bytes = queue.shift();
    try {
      sourceBuffer.appendBuffer(bytes);
    } catch (e) {
      onState('append_failed');
      throw e;
    }
  }

  function waitFlushed() {
    if (!sourceBuffer) return Promise.reject(new Error('live player is not open'));
    if (!sourceBuffer.updating && !queue.length) return Promise.resolve();
    return new Promise((resolve) => flushWaiters.push(resolve));
  }

  function open() {
    if (source) return Promise.resolve(sourceBuffer);
    source = new MediaSourceCtor();
    objectUrl = createObjectUrl(source);
    video.src = objectUrl;
    return new Promise((resolve, reject) => {
      const onOpen = () => {
        try {
          sourceBuffer = source.addSourceBuffer(mime);
          if (typeof sourceBuffer.addEventListener === 'function') {
            sourceBuffer.addEventListener('updateend', drainQueue);
          }
          onState('open');
          resolve(sourceBuffer);
        } catch (e) {
          reject(e);
        }
      };
      if (typeof source.addEventListener === 'function') {
        // К fake-MediaSource в node слушатель вызывается синхронно.
        source.addEventListener('sourceopen', onOpen);
        if (source.readyState === 'open') onOpen();
      } else {
        reject(new Error('MediaSource has no addEventListener'));
      }
    });
  }

  async function appendBytes(bytes) {
    if (!sourceBuffer) throw new Error('live player is not open');
    queue.push(bytes);
    drainQueue();
    await waitFlushed();
  }

  async function loadInit() {
    if (initLoaded) return 0;
    if (!sourceBuffer) await open();
    const bytes = await fetchBytes(livePartUrl(liveId, 'init'));
    if (!bytes || bytes.length === 0) throw new Error('empty live init');
    await appendBytes(bytes);
    initLoaded = true;
    onState('init');
    return bytes.length;
  }

  async function appendSegment(seq) {
    if (appended.has(seq)) return false;
    if (!initLoaded) await loadInit();
    const bytes = await fetchBytes(livePartUrl(liveId, String(seq)));
    if (!bytes || bytes.length === 0) throw new Error(`empty live segment ${seq}`);
    await appendBytes(bytes);
    appended.add(seq);
    onState('segment');
    return true;
  }

  /// Сколько сегментов из `session.segments` ещё не добавлено в буфер.
  function missingSequences(session) {
    const list = Array.isArray(session?.segments) ? session.segments : [];
    return list
      .map((s) => Number(s.seq))
      .filter((seq) => Number.isFinite(seq) && !appended.has(seq))
      .sort((a, b) => a - b);
  }

  /// Догрузить недостающие сегменты (не больше `maxBufferSegments` за раз).
  async function pump(session) {
    const missing = missingSequences(session);
    if (!missing.length) return 0;
    const batch = missing.slice(0, maxBufferSegments);
    let loaded = 0;
    for (const seq of batch) {
      if (await appendSegment(seq)) loaded += 1;
    }
    return loaded;
  }

  /// Перемотка в пределах уже буферизованного (DVR разрешает Rust-политика).
  function seek(seconds) {
    if (!Number.isFinite(seconds) || seconds < 0) return false;
    const buffered = video.buffered;
    if (!buffered || buffered.length === 0) return false;
    for (let i = 0; i < buffered.length; i += 1) {
      if (seconds >= buffered.start(i) && seconds <= buffered.end(i)) {
        video.currentTime = seconds;
        onState('seek');
        return true;
      }
    }
    return false;
  }

  function bufferedEnd() {
    const buffered = video.buffered;
    if (!buffered || buffered.length === 0) return 0;
    return buffered.end(buffered.length - 1);
  }

  function close() {
    if (source) {
      try {
        if (typeof source.endOfStream === 'function' && source.readyState === 'open') {
          source.endOfStream();
        }
      } catch (_) {
        // endOfStream на закрытом источнике — не ошибка закрытия
      }
    }
    source = null;
    sourceBuffer = null;
    queue.length = 0;
    appended.clear();
    initLoaded = false;
    if (objectUrl) {
      try {
        revokeObjectUrl(objectUrl);
      } catch (_) {
        // URL может быть уже отозван средой
      }
      objectUrl = '';
    }
    video.src = '';
    onState('closed');
  }

  return {
    liveId,
    open,
    loadInit,
    appendSegment,
    pump,
    missingSequences,
    seek,
    bufferedEnd,
    close,
    appendedCount: () => appended.size,
    isOpen: () => Boolean(sourceBuffer),
  };
}

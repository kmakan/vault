// Набор мутаций: видео-протокол sfera-media (stream.rs, ADR-013).
export default {
  id: 'rust-video-stream',
  file: 'sfera/crates/social-ffi/src/stream.rs',
  smoke: 'cargo test -p social-ffi stream::',
  crate: 'sfera',
  pkg: 'social-ffi',
  kind: 'all',
  mutations: [
    { name: 'видео-путь /video/<id>/<blob> не разбирается',
      pattern: '        ["video", video_id, blob_id]\n            if valid_blob_id(video_id) && valid_blob_id(blob_id) =>',
      replacement: '        ["video", video_id, blob_id]\n            if false && valid_blob_id(video_id) && valid_blob_id(blob_id) =>' },
    { name: 'video range всегда отдаёт файл целиком',
      pattern: '        Err(_) => open_video_range(state.keys_dir(), video_id, blob_id, range),\n    };',
      replacement: '        Err(_) => open_video_range(state.keys_dir(), video_id, blob_id, Range { start: 0, end: None }),\n    };' },
    { name: 'Content-Range видео завышает конец на байт',
      pattern: '        mime: opened.mime,\n        content_range: Some(format!(\n            "bytes {}-{}/{}",\n            opened.start,\n            opened.end.saturating_sub(1),\n            opened.size\n        )),\n        bytes: opened.bytes,\n    }\n}\n\n/// Адрес видео',
      replacement: '        mime: opened.mime,\n        content_range: Some(format!(\n            "bytes {}-{}/{}",\n            opened.start,\n            opened.end,\n            opened.size\n        )),\n        bytes: opened.bytes,\n    }\n}\n\n/// Адрес видео' },
    { name: 'URL видео подставляет video_id вместо blob_id',
      pattern: '        format!("{MEDIA_SCHEME}://localhost/video/{video_id}/{blob_id}")',
      replacement: '        format!("{MEDIA_SCHEME}://localhost/video/{video_id}/{video_id}")' },
  ],
};

// Набор мутаций: публикация видео (social-ffi/video.rs, ADR-013).
export default {
  id: 'rust-video-publish',
  file: 'sfera/crates/social-ffi/src/video.rs',
  smoke: 'cargo test -p social-ffi video::tests::publish',
  crate: 'sfera',
  pkg: 'social-ffi',
  kind: 'all',
  mutations: [
    { name: 'отсутствующий входной файл не отвергается',
      pattern: '    if !input.is_file() {',
      replacement: '    if false {' },
    { name: 'политика чужого владельца принимается',
      pattern: '            if p.owner_fp != owner_fp {',
      replacement: '            if false {' },
    { name: 'ключ файла всегда нулевой',
      pattern: '    let file_key = social_media::generate_file_key();',
      replacement: '    let file_key = [0u8; 32];' },
    { name: 'политика по умолчанию принадлежит чужому владельцу',
      pattern: '        None => VideoPolicy::private(owner_fp, req.now),',
      replacement: '        None => VideoPolicy::private("owner:wrong", req.now),' },
  ],
};

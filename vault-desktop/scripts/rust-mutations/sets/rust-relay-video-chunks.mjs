// Набор мутаций: rust-relay-video-chunks — релейный кеш шифрованных сегментов
// видео (Phase 6.1, ADR-013). Меряется граница доступа и целостность:
//   • без тикета/с тикетом на другой blob шифроблоб не отдать;
//   • просроченный тикет не работает;
//   • put-тикет одноразовый;
//   • хеш тела сверяется с blob_id (адрес = SHA-256 шифрованного файла);
//   • лимит сегмента и квота кеша соблюдаются;
//   • Range за границей файла отвергается.
export default {
  id: 'rust-relay-video-chunks',
  crate: 'vault-relay',
  pkg: 'vault-relay',
  kind: 'all',
  file: 'vault-relay/src/video_chunks.rs',
  smoke: 'cargo test -p vault-relay --lib video_chunks',
  timeoutMs: 600_000,
  mutations: [
    { name: 'тикет на другой blob отдаёт чужой шифроблоб',
      pattern: '            if t.blob_id != blob_id {\n                return Err(CacheError::BadTicket);\n            }\n            if now >= t.expires_at {\n                return Err(CacheError::TicketExpired);\n            }\n        }\n        let path = self.blob_path(blob_id);',
      replacement: '            if now >= t.expires_at {\n                return Err(CacheError::TicketExpired);\n            }\n        }\n        let path = self.blob_path(blob_id);' },
    { name: 'просроченный get-тикет продолжает отдавать blob',
      pattern: '            if t.blob_id != blob_id {\n                return Err(CacheError::BadTicket);\n            }\n            if now >= t.expires_at {\n                return Err(CacheError::TicketExpired);\n            }\n        }\n        let path = self.blob_path(blob_id);',
      replacement: '            if t.blob_id != blob_id {\n                return Err(CacheError::BadTicket);\n            }\n            if false {\n                return Err(CacheError::TicketExpired);\n            }\n        }\n        let path = self.blob_path(blob_id);' },
    { name: 'put-тикет принимается повторно',
      pattern: '            if t.used {\n                return Err(CacheError::TicketUsed);\n            }',
      replacement: '            if false {\n                return Err(CacheError::TicketUsed);\n            }' },
    { name: 'хеш тела не сверяется с blob_id',
      pattern: '        if sha256_hex(bytes) != blob_id {\n            return Err(CacheError::HashMismatch);\n        }',
      replacement: '        if false {\n            return Err(CacheError::HashMismatch);\n        }' },
    { name: 'лимит размера сегмента не соблюдается',
      pattern: '        if len > self.max_chunk_bytes {\n            return Err(CacheError::TooLarge);\n        }',
      replacement: '        if false {\n            return Err(CacheError::TooLarge);\n        }' },
    { name: 'квота кеша не соблюдается',
      pattern: '        if total.saturating_add(len) > self.quota_bytes {\n            return Err(CacheError::QuotaExceeded);\n        }',
      replacement: '        if false {\n            return Err(CacheError::QuotaExceeded);\n        }' },
    { name: 'Range за границей файла принимается',
      pattern: '        if end < start || end >= total {\n            return Err(CacheError::BadRange);\n        }',
      replacement: '        if end < start {\n            return Err(CacheError::BadRange);\n        }\n        let end = if end >= total { total - 1 } else { end };' },
    { name: 'повторный delete-тикет всё равно отвечает успехом',
      pattern: '            if t.used { return Err(CacheError::TicketUsed); }',
      replacement: '            if t.used { return Ok(0); }' },
    { name: 'delete удаляет блоб по тикету чужого blob',
      pattern: '            if t.blob_id != blob_id { return Err(CacheError::BadTicket); }',
      replacement: '            if false { return Err(CacheError::BadTicket); }' },
    { name: 'delete не возвращает квоту кеша',
      pattern: '        Ok(inner.sizes.remove(blob_id).unwrap_or(0))',
      replacement: '        Ok(0)' },
  ],
};

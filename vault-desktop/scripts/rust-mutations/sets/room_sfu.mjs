// Набор мутаций: room_sfu — SFU-комната релея (потолок, маршрут, удаление).
// Проверяется тестами vault-relay::room_sfu::tests.
export default {
  id: 'rust-room-sfu',
  file: 'vault-relay/src/room_sfu.rs',
  smoke: 'cargo test -p vault-relay room_sfu',
  crate: 'vault-relay',
  pkg: 'vault-relay',
  kind: 'lib',
  mutations: [
    { name: 'потолок комнаты пропускает лишнего участника',
      pattern: '        if room.peers.len() >= room.cap as usize {',
      replacement: '        if room.peers.len() > room.cap as usize {' },
    { name: 'пустая комната не удаляется после ухода последнего',
      pattern: '            if room.peers.is_empty() {\n                self.rooms.remove(room_id);\n            }',
      replacement: '            if false {\n                self.rooms.remove(room_id);\n            }' },
    { name: 'маршрут рассылает пакет самому отправителю (эхо)',
      pattern: '            .filter(|p| p.conn_id != from)',
      replacement: '            .filter(|_p| true)' },
    { name: 'маршрут принимает пакет от не-участника комнаты',
      pattern: '        if !room.peers.iter().any(|p| p.conn_id == from) {',
      replacement: '        if false {' },
    { name: 'счётчик пересланных пакетов не растёт',
      pattern: '            room.forwarded = room.forwarded.saturating_add(1);',
      replacement: '            room.forwarded = room.forwarded;' },
  ],
};

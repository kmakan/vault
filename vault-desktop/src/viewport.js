// Реактивное состояние размеров окна для компонентов.
// Инициализируется один раз; в Node (смоуки) window отсутствует — значения по умолчанию.
import { reactive } from 'vue';

export const viewportState = reactive({
  width: typeof window !== 'undefined' ? window.innerWidth : 1280,
  height: typeof window !== 'undefined' ? window.innerHeight : 800,
});

let installed = false;
function install() {
  if (installed || typeof window === 'undefined') return;
  installed = true;
  window.addEventListener('resize', () => {
    viewportState.width = window.innerWidth;
    viewportState.height = window.innerHeight;
  });
}
install();

export function isMobileViewport() {
  return viewportState.width < 768 || viewportState.height < 480;
}

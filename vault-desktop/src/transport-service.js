// Root-адаптер правила чипа транспорта для компонентов.
export { transportView } from './features/transport.js';

import { cycleTransportPreference as featureCycleTransportPreference } from './features/transport.js';
export function cycleTransportPreference() { return featureCycleTransportPreference(); }

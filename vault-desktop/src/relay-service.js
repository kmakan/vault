// Root-адаптер действий релея для компонентов.
import { relayExplainDelivery as featureExplain } from './features/relay.js';
import { relayState } from './relay-state.js';
export function relayExplainDelivery() {
  return featureExplain({ relayDeliveryMode: () => relayState.state.relayDeliveryMode });
}

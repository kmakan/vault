// Форматирование и разбор форм экрана заказов Sfera.
// Бизнес-вердикты (суммы/допустимость) приходят полями DTO из Rust;
// здесь только слова/копейки/локальное время.

export function price(kopecks) {
  return kopecks == null ? '—' : `${(kopecks / 100).toFixed(2)} ₽`;
}

export function when(ts) {
  return ts ? new Date(ts * 1000).toLocaleString() : '—';
}

export function invoiceVerdict(order, api) {
  if (!order?.quote || order.invoice_difference_kopecks == null) return '';
  const diff = order.invoice_difference_kopecks;
  if (diff === 0 && order.invoice_matches_catalog) {
    return api.t('orders_invoice_matches');
  }
  if (diff > 0) {
    return api.t('orders_invoice_above', { amount: price(diff) });
  }
  if (diff < 0) {
    return api.t('orders_invoice_below', { amount: price(-diff) });
  }
  return '';
}

export function orderFacts(order, api) {
  const facts = [];
  const diff = order?.payment_difference_kopecks;
  if (diff != null && diff < 0) {
    facts.push(api.t('orders_fact_short', { amount: price(-diff) }));
  }
  const catalogGap = order?.invoice_difference_kopecks;
  if (catalogGap) {
    facts.push(
      api.t(
        catalogGap > 0 ? 'orders_fact_catalog_above' : 'orders_fact_catalog_below',
        { amount: price(Math.abs(catalogGap)) },
      ),
    );
  }
  if (order?.invoice_items_changed) facts.push(api.t('orders_fact_items'));
  if (order?.refunded_kopecks > 0) {
    facts.push(api.t('orders_fact_refunded', { amount: price(order.refunded_kopecks) }));
  }
  return facts;
}

export function orderHasProblem(order) {
  const diff = order?.payment_difference_kopecks;
  return Boolean((diff != null && diff < 0) || order?.invoice_difference_kopecks || order?.invoice_items_changed);
}

export function invoiceVerdictClass(order) {
  const diff = order?.invoice_difference_kopecks;
  if (diff == null) return 'muted';
  return diff === 0 && order.invoice_matches_catalog ? 'order-ok' : 'order-warn';
}

export function contactLabel(fp, state) {
  if (!fp) return '';
  const name = state?.contactProfiles?.[fp]?.profile?.display_name;
  return name ? `${name} (${fp})` : fp;
}

export function toKopecks(text) {
  const value = Number(String(text).replace(',', '.').trim());
  if (!Number.isFinite(value) || value < 0) throw new Error('amount required');
  return Math.round(value * 100);
}

export function parseLabels(text) {
  return String(text)
    .split(',')
    .map((label) => label.trim())
    .filter(Boolean);
}

export function toSlot(startText, endText) {
  if (!startText && !endText) return null;
  if (!startText || !endText) return null;
  const start = Math.floor(new Date(startText).getTime() / 1000);
  const end = Math.floor(new Date(endText).getTime() / 1000);
  if (!Number.isFinite(start) || !Number.isFinite(end)) return null;
  return { start, end };
}

export function catalogLabel(item, api) {
  const stock = item.in_stock ? '' : ` · ${api.t('orders_catalog_out_of_stock')}`;
  return `${item.title} · ${price(item.price_kopecks)} · ${item.sku}${stock}`;
}

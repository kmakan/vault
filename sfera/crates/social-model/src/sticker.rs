//! Стикер-пак (`sticker_pack_v1`): подписанный набор стикеров как товар.
//!
//! Распределённая модель: пак — обычная подписанная запись автора (домен
//! `sfera-sticker:v1\0`), сами картинки — зашифрованные blob'ы устройства
//! автора или платного облака. Каталог паков — подписанный список (как
//! каталог ботов Vault); цена в копейках, 0 = бесплатный. Комиссия каталога
//! и покупка идут существующим чекаутом (ЮKassa + релей), без магазинных IAP.

use serde::{Deserialize, Serialize};

use crate::post as signing;
/// Домен подписи права доступа к платному паку (подписывает автор пака).
pub const ENTITLEMENT_DOMAIN: &[u8] = b"sfera-sticker-entitlement:v1\0";
use crate::Author;

pub const STICKER_DOMAIN: &[u8] = b"sfera-sticker:v1\0";
/// Потолок стикеров в одном паке.
pub const MAX_STICKERS_PER_PACK: u16 = 120;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StickerPackV1 {
    pub author: Author,
    pub ts: u64,
    pub pack_id: String,
    pub title: String,
    /// Цена в копейках: 0 — бесплатный пак.
    pub price_kopecks: u64,
    /// Id зашифрованных картинок (hex), порядок важен.
    pub stickers: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedStickerPack {
    pub pack: StickerPackV1,
    pub sig: String,
}

impl StickerPackV1 {
    pub fn validate(&self) -> Result<(), String> {
        if self.pack_id.len() < 8 {
            return Err("pack_id too short".to_string());
        }
        if self.title.trim().is_empty() {
            return Err("pack title is empty".to_string());
        }
        if self.stickers.is_empty() {
            return Err("pack has no stickers".to_string());
        }
        if self.stickers.len() > MAX_STICKERS_PER_PACK as usize {
            return Err(format!("pack exceeds {MAX_STICKERS_PER_PACK} stickers"));
        }
        if self.stickers.iter().any(|s| s.is_empty()) {
            return Err("empty sticker id in pack".to_string());
        }
        if self.author.pub_key.is_empty() {
            return Err("pack author has no key".to_string());
        }
        Ok(())
    }

    pub fn is_paid(&self) -> bool {
        self.price_kopecks > 0
    }
}

/// Собрать и подписать пак. Цена — в копейках (0 = бесплатно).
pub fn compose_pack(
    seed_hex: &str,
    ts: u64,
    pack_id: &str,
    title: &str,
    price_kopecks: u64,
    stickers: &[&str],
) -> Result<SignedStickerPack, String> {
    let author = Author::from_public_key_hex(&signing::public_key_hex(seed_hex)?)?;
    let pack = StickerPackV1 {
        author,
        ts,
        pack_id: pack_id.to_string(),
        title: title.to_string(),
        price_kopecks,
        stickers: stickers.iter().map(|s| s.to_string()).collect(),
    };
    pack.validate()?;
    let sig = signing::sign_with_domain(STICKER_DOMAIN, seed_hex, &pack)?;
    Ok(SignedStickerPack { pack, sig })
}

pub fn verify_pack(signed: &SignedStickerPack) -> bool {
    signed.pack.validate().is_ok()
        && signing::verify_with_domain(STICKER_DOMAIN, &signed.pack, &signed.pack.author, &signed.sig)
}

/// Канонический SKU заказа для покупки пака: `sticker:<fp продавца>|<pack_id>`
/// (разделитель `|`, потому что fp сам содержит двоеточия).
/// Одно правило и в создании заказа, и при его разборе продавцом — иначе
/// продавец не смог бы сопоставить оплату с паком.
pub const ORDER_SKU_PREFIX: &str = "sticker:";

pub fn order_sku(seller_fp: &str, pack_id: &str) -> String {
    format!("{ORDER_SKU_PREFIX}{seller_fp}|{pack_id}")
}

/// Разобрать SKU заказа как покупку пака: (fp продавца, pack_id).
pub fn parse_order_sku(sku: &str) -> Option<(String, String)> {
    let rest = sku.strip_prefix(ORDER_SKU_PREFIX)?;
    let (fp, pack_id) = rest.split_once('|')?;
    if fp.is_empty() || pack_id.len() < 8 {
        return None;
    }
    Some((fp.to_string(), pack_id.to_string()))
}

/// Право доступа покупателя к платному паку: автор пака подписывает
/// «покупателю <buyer> открыт пак <pack_id> за <price_kopecks>». Сервер не
/// участвует в проверке — магазин/приложение видит подпись; без права
/// закрытые блобы пака не расшифровываются (ключ пака отдаёт автор).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackEntitlementV1 {
    pub seller: Author,
    pub pack_id: String,
    pub buyer: Author,
    pub ts: u64,
    pub price_kopecks: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedEntitlement {
    pub entitlement: PackEntitlementV1,
    pub sig: String,
}

/// Выдать право доступа (подпись — ключом автора пака).
pub fn issue_entitlement(
    seller_seed_hex: &str,
    pack_id: &str,
    buyer_pub_hex: &str,
    ts: u64,
    price_kopecks: u64,
) -> Result<SignedEntitlement, String> {
    let seller = Author::from_public_key_hex(&signing::public_key_hex(seller_seed_hex)?)?;
    let buyer = Author::from_public_key_hex(buyer_pub_hex)?;
    if pack_id.len() < 8 {
        return Err("pack_id too short".to_string());
    }
    if seller.fp.as_str() == buyer.fp.as_str() {
        return Err("cannot sell pack to self".to_string());
    }
    let entitlement = PackEntitlementV1 {
        seller,
        pack_id: pack_id.to_string(),
        buyer,
        ts,
        price_kopecks,
    };
    let sig = signing::sign_with_domain(ENTITLEMENT_DOMAIN, seller_seed_hex, &entitlement)?;
    Ok(SignedEntitlement { entitlement, sig })
}

/// Право верно и выдано именно `buyer_fp` на пак `pack_id`.
pub fn entitlement_valid(signed: &SignedEntitlement, pack_id: &str, buyer_fp: &str) -> bool {
    signed.entitlement.pack_id == pack_id
        && signed.entitlement.buyer.fp.as_str() == buyer_fp
        && signing::verify_with_domain(
            ENTITLEMENT_DOMAIN,
            &signed.entitlement,
            &signed.entitlement.seller,
            &signed.sig,
        )
}

/// Право соответствует паку: тот же продавец, тот же pack_id и **та же цена**
/// (продавец не может выписать право дешевле/дороже опубликованной цены пака).
pub fn entitlement_matches_pack(pack: &SignedStickerPack, ent: &SignedEntitlement) -> bool {
    verify_pack(pack)
        && entitlement_valid(ent, &pack.pack.pack_id, ent.entitlement.buyer.fp.as_str())
        && ent.entitlement.seller.fp.as_str() == pack.pack.author.fp.as_str()
        && ent.entitlement.price_kopecks == pack.pack.price_kopecks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed() -> String { "55".repeat(32) }

    #[test]
    fn free_and_paid_packs_are_signed() {
        let free = compose_pack(&seed(), 10, "pack0001aa", "Коты", 0, &["b1", "b2"]).unwrap();
        assert!(verify_pack(&free));
        assert!(!free.pack.is_paid());
        let paid = compose_pack(&seed(), 10, "pack0002bb", "Коты Pro", 19_900, &["b1"]).unwrap();
        assert!(verify_pack(&paid));
        assert!(paid.pack.is_paid());
        assert_eq!(paid.pack.price_kopecks, 19_900);
    }

    #[test]
    fn order_sku_roundtrip_and_guards() {
        let sku = order_sku("aa:bb:cc", "pack0001aa");
        assert_eq!(sku, "sticker:aa:bb:cc|pack0001aa");
        let (fp, pack_id) = parse_order_sku(&sku).unwrap();
        assert_eq!(pack_id, "pack0001aa");
        assert_eq!(fp, "aa:bb:cc");
        assert_eq!(sku, format!("{}{}|{}", ORDER_SKU_PREFIX, fp, pack_id));
        assert!(parse_order_sku("order-service-1").is_none());
        assert!(parse_order_sku("sticker:|pack0001aa").is_none());
        assert!(parse_order_sku("sticker:aa:bb|short").is_none());
    }

    #[test]
    fn entitlement_price_must_match_published_pack_price() {
        let seller = seed();
        let buyer = "44".repeat(32);
        let buyer_pub = signing::public_key_hex(&buyer).unwrap();
        let pack = compose_pack(&seller, 10, "pack0001aa", "Коты Pro", 19_900, &["b1"]).unwrap();
        let ok = issue_entitlement(&seller, "pack0001aa", &buyer_pub, 100, 19_900).unwrap();
        assert!(entitlement_matches_pack(&pack, &ok));
        let cheap = issue_entitlement(&seller, "pack0001aa", &buyer_pub, 100, 100).unwrap();
        assert!(!entitlement_matches_pack(&pack, &cheap), "право дешевле цены пака отклоняется");
        let other_pack = compose_pack(&seller, 10, "pack0002bb", "Другой", 19_900, &["b1"]).unwrap();
        assert!(!entitlement_matches_pack(&other_pack, &ok));
    }

    #[test]
    fn entitlement_is_bound_to_buyer_and_pack() {
        let seller = seed();
        let buyer = "44".repeat(32);
        let buyer_pub = signing::public_key_hex(&buyer).unwrap();
        let buyer_fp = Author::from_public_key_hex(&buyer_pub).unwrap().fp;
        let e = issue_entitlement(&seller, "pack0001aa", &buyer_pub, 100, 19_900).unwrap();
        assert!(entitlement_valid(&e, "pack0001aa", buyer_fp.as_str()));
        assert!(!entitlement_valid(&e, "pack0002bb", buyer_fp.as_str()), "другой пак");
        assert!(!entitlement_valid(&e, "pack0001aa", "чужой"), "другой покупатель");
        let mut bad = e.clone();
        bad.entitlement.price_kopecks = 0;
        assert!(!entitlement_valid(&bad, "pack0001aa", buyer_fp.as_str()), "подмена цены");
    }

    #[test]
    fn entitlement_edges() {
        let seller = seed();
        let buyer = "44".repeat(32);
        let buyer_pub = signing::public_key_hex(&buyer).unwrap();
        assert!(issue_entitlement(&seller, "short", &buyer_pub, 1, 10).is_err());
        let seller_pub = signing::public_key_hex(&seller).unwrap();
        assert!(issue_entitlement(&seller, "pack0001aa", &seller_pub, 1, 10).is_err(), "себе продавать нельзя");
    }

    #[test]
    fn pack_validation_edges() {
        assert!(compose_pack(&seed(), 10, "short", "x", 0, &["b1"]).is_err());
        assert!(compose_pack(&seed(), 10, "pack0001aa", " ", 0, &["b1"]).is_err());
        assert!(compose_pack(&seed(), 10, "pack0001aa", "x", 0, &[]).is_err());
        assert!(compose_pack(&seed(), 10, "pack0001aa", "x", 0, &[""]).is_err());
        let many: Vec<&str> = (0..=MAX_STICKERS_PER_PACK).map(|_| "b").collect();
        assert!(compose_pack(&seed(), 10, "pack0001aa", "x", 0, &many).is_err());
    }

    #[test]
    fn tampered_price_or_title_fails() {
        let mut p = compose_pack(&seed(), 10, "pack0001aa", "Коты", 0, &["b1"]).unwrap();
        p.pack.price_kopecks = 500;
        assert!(!verify_pack(&p), "подмена цены ломает подпись");
        let mut q = compose_pack(&seed(), 10, "pack0001aa", "Коты", 100, &["b1"]).unwrap();
        q.pack.title = "Другое".into();
        assert!(!verify_pack(&q));
    }
}

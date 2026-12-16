//! Сборка страниц открытых аккаунтов Sfera из JSON-спеки.
//!
//! Запуск: `cargo run -p social-profile --example make_project_pages -- spec.json out_dir`
//! Спека — массив объектов: { file, seed, ts, display_name, username, status,
//! bio, location, occupation, links:[{label,url}], interests:[], languages:[] }.
//! Профиль подписывается v2-доменом, проверяется и пишется как
//! `<out_dir>/<file>.json` (имя файла = ключ витрины: fp без двоеточий).

use social_model::{post as signing, Author};
use sha2::{Digest, Sha256};
use social_profile::v2::{
    canonical_profile_v2, sign_profile_v2, verify_profile_v2, ProfileV2, Storage, Visibility,
    FORMAT_VERSION_V2,
};
use social_profile::{AvatarRef, ProfileLink, PROFILE_KIND};
use storage_api::BlobId;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let spec_path = args.next().ok_or("usage: make_project_pages <spec.json> <out_dir>")?;
    let out_dir = args.next().ok_or("usage: make_project_pages <spec.json> <out_dir>")?;
    let blobs_dir = args.next();
    let spec: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&spec_path)?)?;
    let list = spec.as_array().ok_or("spec must be a JSON array")?;
    std::fs::create_dir_all(&out_dir)?;
    // Картинка → AvatarRef: содержимое кладётся в блоб-хранилище по SHA-256
    // (адресация содержимым, как у storage-local: <hex>.blob).
    let put_image = |path: &str, mime: &str| -> Result<AvatarRef, Box<dyn std::error::Error>> {
        let bytes = std::fs::read(path)?;
        let digest: [u8; 32] = Sha256::digest(&bytes).into();
        let blob_id = BlobId::from_bytes(digest);
        if let Some(dir) = &blobs_dir {
            std::fs::create_dir_all(dir)?;
            std::fs::write(std::path::Path::new(dir).join(format!("{}.blob", blob_id.to_hex())), &bytes)?;
        }
        Ok(AvatarRef { blob_id, mime: mime.to_string(), size: bytes.len() as u64 })
    };
    for item in list {
        let file = item["file"].as_str().ok_or("file required")?;
        let seed = item["seed"].as_str().ok_or("seed required")?;
        let pub_key = signing::public_key_hex(seed)?;
        let author = Author::from_public_key_hex(&pub_key)?;
        let mut links = Vec::new();
        if let Some(arr) = item["links"].as_array() {
            for l in arr {
                links.push(ProfileLink {
                    label: l["label"].as_str().unwrap_or("").to_string(),
                    url: l["url"].as_str().unwrap_or("").to_string(),
                });
            }
        }
        let str_vec = |v: &serde_json::Value| -> Vec<String> {
            v.as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default()
        };
        let opt = |k: &str| item.get(k).and_then(|v| v.as_str()).map(str::to_string);
        let profile = ProfileV2 {
            v: FORMAT_VERSION_V2,
            kind: PROFILE_KIND.to_string(),
            author,
            ts: item["ts"].as_u64().unwrap_or(0),
            display_name: item["display_name"].as_str().unwrap_or("").to_string(),
            bio: item["bio"].as_str().unwrap_or("").to_string(),
            avatar: match item["avatar"].as_str() {
                Some(p) => Some(put_image(p, item["avatar_mime"].as_str().unwrap_or("image/png"))?),
                None => None,
            },
            links,
            username: opt("username"),
            status: opt("status"),
            cover: match item["cover"].as_str() {
                Some(p) => Some(put_image(p, item["cover_mime"].as_str().unwrap_or("image/png"))?),
                None => None,
            },
            location: opt("location"),
            birth_date: None,
            occupation: opt("occupation"),
            interests: str_vec(&item["interests"]),
            pronouns: None,
            languages: str_vec(&item["languages"]),
            visibility: Visibility::Public,
            storage: Storage::Cloud,
        };
        canonical_profile_v2(&profile)?;
        let signed = sign_profile_v2(seed, &profile)?;
        if !verify_profile_v2(&signed) {
            return Err(format!("{file}: signature verification failed").into());
        }
        let key: String = signed
            .profile
            .author
            .fp
            .as_str()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        let suffix = item["path_key"].as_str().unwrap_or(file);
        let out = std::path::Path::new(&out_dir).join(format!("{suffix}.json"));
        std::fs::write(&out, serde_json::to_string_pretty(&signed)?)?;
        println!("{file}: fp={} file={} key {}..", signed.profile.author.fp.as_str(), out.display(), &key[..key.len().min(12)]);
    }
    Ok(())
}

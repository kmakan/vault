//! Подписанный публичный комментарий через доменные функции, без Tauri/GTK.
//! Используется только в изолированной приёмке, не содержит учётных данных.
use social_discussion::{compose_comment, new_comment_id, DiscussionTarget};
use social_paid::PublicFeed;
use social_post::SignedPost;

fn main() {
    let root = std::path::PathBuf::from(std::env::var("SFERA_PUBLIC_SERVER_ROOT").unwrap());
    let channel_id = std::env::var("SFERA_SYNC_CHANNEL").unwrap();
    let base_url = std::env::var("SFERA_SYNC_URL").unwrap();
    let feed = PublicFeed::load_from(&root.join(format!("{channel_id}.json"))).unwrap().unwrap();
    let post: SignedPost = feed.posts.last().unwrap().clone();
    let comment = compose_comment(
        &"02".repeat(32),
        &new_comment_id().unwrap(),
        DiscussionTarget {
            post_id: social_public::comment::post_ref(&post).unwrap(),
            post_author: feed.channel.creator.fp.clone(),
            audience: post.post.audience.clone(),
        },
        None,
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(),
        "Комментарий читателя",
        vec![],
    ).unwrap();
    social_public::comment::verify_for_post(&feed, &post, &comment).unwrap();
    let target = comment.comment.target.post_id.to_hex();
    let url = format!("{}/sfera/public/comments/{channel_id}/{target}", base_url.trim_end_matches('/'));
    ureq::post(&url).header("Content-Type", "application/json").send_json(&comment).unwrap();
    println!("PUBLIC_COMMENT_SENT target={target}");
}

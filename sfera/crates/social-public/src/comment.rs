//! Публичное обсуждение: тот же SignedComment, но проверенная привязка
//! именно к публичному посту канала. E2E attestation и книга контактов не
//! требуются: подпись поста автора канала сама является авторизацией витрины.

use social_discussion::{PostRef, SignedComment};
use social_paid::{PublicFeed, PublicFeedError};
use social_post::SignedPost;

#[derive(Debug)]
pub enum CommentError {
    Feed(PublicFeedError),
    Discussion(social_discussion::DiscussionError),
    UnknownPost,
    WrongChannel,
    WrongPostAuthor,
    NotPublic,
    UnknownParent,
}

impl std::fmt::Display for CommentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Feed(error) => write!(f, "public feed: {error}"),
            Self::Discussion(error) => write!(f, "discussion: {error}"),
            Self::UnknownPost => f.write_str("public comment post is not in this channel"),
            Self::WrongChannel => f.write_str("public comment belongs to another channel"),
            Self::WrongPostAuthor => f.write_str("public comment post author is not the channel creator"),
            Self::NotPublic => f.write_str("public comment requires a public post"),
            Self::UnknownParent => f.write_str("public comment parent is not in this post"),
        }
    }
}

impl std::error::Error for CommentError {}

impl From<PublicFeedError> for CommentError {
    fn from(error: PublicFeedError) -> Self { Self::Feed(error) }
}

impl From<social_discussion::DiscussionError> for CommentError {
    fn from(error: social_discussion::DiscussionError) -> Self { Self::Discussion(error) }
}

pub fn post_ref(post: &SignedPost) -> Result<PostRef, CommentError> {
    PostRef::from_post(&post.post).map_err(CommentError::Discussion)
}

pub fn verify_for_post(feed: &PublicFeed, post: &SignedPost, comment: &SignedComment) -> Result<(), CommentError> {
    feed.channel.accept_post(post).map_err(PublicFeedError::Channel)?;
    if !matches!(post.post.audience.spec, social_rights::Audience::Public) {
        return Err(CommentError::NotPublic);
    }
    let target = &comment.comment.target;
    if target.audience.id != feed.channel.id {
        return Err(CommentError::WrongChannel);
    }
    if !target.post_author.same(&feed.channel.creator.fp) {
        return Err(CommentError::WrongPostAuthor);
    }
    if target.post_id != post_ref(post)? || target.audience != post.post.audience {
        return Err(CommentError::UnknownPost);
    }
    if !social_discussion::verify_comment(comment) {
        return Err(CommentError::Discussion(social_discussion::DiscussionError::InvalidSignature));
    }
    Ok(())
}

pub fn verify_for_feed(feed: &PublicFeed, comment: &SignedComment) -> Result<SignedPost, CommentError> {
    let post = feed.posts.iter().find(|post| post_ref(post).is_ok_and(|id| id == comment.comment.target.post_id))
        .cloned().ok_or(CommentError::UnknownPost)?;
    verify_for_post(feed, &post, comment)?;
    Ok(post)
}

#[cfg(test)]
mod tests {
    use super::*;
    use social_discussion::{compose_comment, DiscussionTarget};
    use social_paid::{PublicChannel, PublicFeed};
    use social_post::PostAudience;
    use social_rights::Audience;

    const AUTHOR: &str = "0100000000000000000000000000000000000000000000000000000000000001";
    const READER: &str = "0200000000000000000000000000000000000000000000000000000000000002";

    fn feed() -> (PublicFeed, SignedPost) {
        let channel = PublicChannel::create("news", AUTHOR, "Новости", "", 1).unwrap();
        let post = social_post::compose(AUTHOR, 1, "Пост", PostAudience {
            id: "news".into(), epoch: 1, spec: Audience::Public,
        }, vec![]).unwrap();
        let mut feed = PublicFeed::new(channel).unwrap();
        feed.publish(post.clone()).unwrap();
        (feed, post)
    }

    fn comment(feed: &PublicFeed, post: &SignedPost) -> SignedComment {
        compose_comment(
            READER, &social_discussion::new_comment_id().unwrap(),
            DiscussionTarget {
                post_id: post_ref(post).unwrap(),
                post_author: feed.channel.creator.fp.clone(),
                audience: post.post.audience.clone(),
            }, None, 2, "Комментарий читателя", vec![],
        ).unwrap()
    }

    #[test]
    fn public_comment_is_bound_to_signed_post_and_channel() {
        let (feed, post) = feed();
        let comment = comment(&feed, &post);
        assert_eq!(verify_for_feed(&feed, &comment).unwrap(), post);
        let mut wrong = comment.clone();
        wrong.comment.target.audience.id = "other".into();
        assert!(matches!(verify_for_feed(&feed, &wrong), Err(CommentError::WrongChannel)));
        let mut forged = comment.clone();
        forged.comment.body = "Подмена".into();
        assert!(verify_for_feed(&feed, &forged).is_err());
        let mut other_post = post.clone();
        other_post.post.body = "Другой пост".into();
        other_post.sig = social_model::post::sign_with_domain(
            social_model::post::SIGN_DOMAIN, AUTHOR, &other_post.post,
        ).unwrap();
        assert!(matches!(verify_for_post(&feed, &other_post, &comment), Err(CommentError::UnknownPost)));
    }
}

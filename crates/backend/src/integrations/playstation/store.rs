//! The PlayStation Store: the wishlist and the pictures of a game.

use futures_util::future::join_all;
use reqwest::header;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use uroboros_shared::{AccountList, Platform, PlatformGame, Screenshot, Showcase};

use super::{NAME, PlayStation};
use crate::{
    error::{Error, Result},
    integrations::fetch_json,
};

/// Store lookups running at the same time.
const STORE_REQUESTS: usize = 8;

// Queries of the PlayStation Store site. The store only answers queries it knows, by the hash of
// their text, so these must stay byte for byte as the site prints them: fields in alphabetical
// order, `__typename` everywhere and a newline at the end.
const WISHLIST_QUERY: &str = "query wcaRetrieveWishlist {
  storeWishlist {
    __typename
    id
  }
}
";
const MEDIA_FRAGMENTS: &str = "fragment ConceptMedia on Concept {
  __typename
  id
  media {
    __typename
    role
    type
    url
  }
  name
  personalizedMeta {
    __typename
    media {
      __typename
      role
      type
      url
    }
  }
}

fragment ProductMedia on Product {
  __typename
  id
  media {
    __typename
    role
    type
    url
  }
  name
  personalizedMeta {
    __typename
    media {
      __typename
      role
      type
      url
    }
  }
}

";
const PRODUCT_QUERY: &str = "query productRetrieveForMedia($productId: String!) {
  productRetrieve(productId: $productId) {
    __typename
    concept {
      __typename
      ...ConceptMedia
    }
    ...ProductMedia
  }
}
";
const CONCEPT_QUERY: &str = "query conceptRetrieveForMedia($conceptId: String!) {
  conceptRetrieve(conceptId: $conceptId) {
    __typename
    defaultProduct {
      __typename
      ...ProductMedia
    }
    ...ConceptMedia
  }
}
";

#[derive(Deserialize)]
struct StoreReply {
    #[serde(default)]
    data: Value,
    #[serde(default)]
    errors: Vec<StoreError>,
}

#[derive(Deserialize)]
struct StoreError {
    message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wishlist {
    store_wishlist: Vec<WishlistItem>,
}

#[derive(Deserialize)]
struct WishlistItem {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProductReply {
    product_retrieve: StoreItem,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConceptReply {
    concept_retrieve: StoreItem,
}

#[derive(Deserialize)]
struct StoreItem {
    name: String,
    media: Option<Vec<Media>>,
}

#[derive(Deserialize)]
struct Media {
    role: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    url: Option<String>,
}

impl StoreItem {
    fn into_showcase(self) -> Showcase {
        let media = self.media.unwrap_or_default().into_iter();
        Showcase {
            screenshots: media
                .filter(|media| media.role.as_deref() == Some("SCREENSHOT"))
                .filter_map(|media| media.url)
                .map(|url| Screenshot {
                    thumb_url: url.clone(),
                    url,
                    explicit: false,
                })
                .collect(),
            ..Showcase::default()
        }
    }

    fn into_game(self, id: String) -> PlatformGame {
        let mut images: Vec<Media> = self
            .media
            .unwrap_or_default()
            .into_iter()
            .filter(|media| media.kind.as_deref() == Some("IMAGE"))
            .collect();
        // `MASTER` is the square art, the same shape as the one of played games.
        images.sort_by_key(|media| media.role.as_deref() != Some("MASTER"));
        PlatformGame {
            list: AccountList::Wishlist,
            image_url: images.into_iter().find_map(|media| media.url),
            ..PlatformGame::new(Platform::Playstation, id, self.name)
        }
    }
}

impl PlayStation {
    /// The pictures the store has of a wished game. It says nothing else about it.
    pub async fn showcase(&self, store_id: &str) -> Result<Showcase> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let token = self.sign_in(&credentials.npsso).await?;
        let item = self
            .store_item(store_id, &token, &credentials.locale)
            .await?;
        Ok(item.into_showcase())
    }

    /// The games of the wishlist, and the ids of the ones the store did not describe.
    pub(super) async fn wishlist(
        &self,
        token: &str,
        locale: &str,
    ) -> Result<(Vec<PlatformGame>, Vec<String>)> {
        let list: Wishlist = self
            .store_query(
                "wcaRetrieveWishlist",
                WISHLIST_QUERY,
                json!({}),
                token,
                locale,
            )
            .await?;
        let mut games = Vec::new();
        let mut unread = Vec::new();
        let mut failure = None;
        for chunk in list.store_wishlist.chunks(STORE_REQUESTS) {
            let lookups: Vec<_> = chunk
                .iter()
                .map(|item| self.store_item(&item.id, token, locale))
                .collect();
            for (item, found) in chunk.iter().zip(join_all(lookups).await) {
                match found {
                    Ok(found) => games.push(found.into_game(item.id.clone())),
                    // The store forgets products it no longer sells.
                    Err(error) => {
                        unread.push(item.id.clone());
                        failure = Some(error);
                    }
                }
            }
        }
        match failure {
            Some(error) if games.is_empty() => Err(error),
            _ => Ok((games, unread)),
        }
    }

    /// The wishlist mixes products, such as `UP9000-PPSA08338_00-ABC`, with numeric concepts,
    /// which are games not for sale yet.
    async fn store_item(&self, id: &str, token: &str, locale: &str) -> Result<StoreItem> {
        if id.bytes().all(|b| b.is_ascii_digit()) {
            let reply: ConceptReply = self
                .store_query(
                    "conceptRetrieveForMedia",
                    &format!("{MEDIA_FRAGMENTS}{CONCEPT_QUERY}"),
                    json!({ "conceptId": id }),
                    token,
                    locale,
                )
                .await?;
            Ok(reply.concept_retrieve)
        } else {
            let reply: ProductReply = self
                .store_query(
                    "productRetrieveForMedia",
                    &format!("{MEDIA_FRAGMENTS}{PRODUCT_QUERY}"),
                    json!({ "productId": id }),
                    token,
                    locale,
                )
                .await?;
            Ok(reply.product_retrieve)
        }
    }

    async fn store_query<T: DeserializeOwned>(
        &self,
        operation: &str,
        query: &str,
        variables: Value,
        token: &str,
        locale: &str,
    ) -> Result<T> {
        let extensions = json!({
            "persistedQuery": { "version": 1, "sha256Hash": query_hash(query) }
        });
        let reply: StoreReply = fetch_json(
            NAME,
            self.http
                .get(format!("{}/op", self.store))
                .query(&[
                    ("operationName", operation),
                    ("variables", &variables.to_string()),
                    ("extensions", &extensions.to_string()),
                ])
                // The store refuses requests a plain browser form could make.
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-psn-store-locale-override", locale)
                .bearer_auth(token),
        )
        .await?;
        // A refused field comes back as `null` next to the error that explains it.
        serde_json::from_value(reply.data).map_err(|_| {
            let reason = reply.errors.into_iter().next().map(|error| error.message);
            let reason = reason.unwrap_or_else(|| "unexpected reply".into());
            Error::upstream(NAME, format!("store: {reason}"))
        })
    }
}

fn query_hash(query: &str) -> String {
    let digest = Sha256::digest(query.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The store confirmed it knows this hash. An edit to the query text would break it.
    #[test]
    fn hashes_queries_like_the_store_site() {
        assert_eq!(
            query_hash(WISHLIST_QUERY),
            "d1100cceb7df0c4699cbcdb83a35003e06729e6578a526d51f694d24e923e6f7"
        );
    }
}

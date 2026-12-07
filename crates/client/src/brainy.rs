//! The meeting's report as a page in brainy, and its transcript as a
//! sub-page of it, through its REST API (`/api/v1`,
//! a personal token or a grant the person signed in to (signin.rs): brainy's
//! apps/server/docs/mcp.md, "REST API"). The page is written as the person,
//! so it lands only where they can write; logbook-server never holds brainy
//! credentials.

use std::path::Path;

use anyhow::{Context, Result, bail};
use base64::Engine;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::finishing::HttpStatus;
use crate::shots::{self, Piece};
pub use crate::signin::Auth;
use crate::transcript::escape;

/// brainy refuses Markdown longer than 200 000 characters in one call
/// (`markdown` in its operations catalog); a long meeting is sent in parts.
const PART: usize = 150_000;

/// The first line of a meeting's transcript page, before the link to its
/// meeting's page: how Ask tells a transcript from another page (ask.rs).
pub const TRANSCRIPT_OF: &str = "Transcript of ";

/// A paragraph that shows as a blank line: brainy keeps no empty one from
/// Markdown, drops one of spaces (a no-break space too) and shows
/// `&nbsp;` as it is written; a zero-width space it keeps, and shows
/// nothing.
pub const BLANK: &str = "\u{200B}";

/// The title of the transcript page of the meeting titled `title`.
pub fn transcript_title(title: &str) -> String {
    format!("Transcript: {title}")
}

pub struct Brainy {
    base: String,
    auth: Auth,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct Created {
    page_id: String,
    url: String,
}

/// A page being written: its id, and its address to show.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Page {
    pub id: String,
    pub url: String,
    /// The collection it is a row of, whose fields the meeting fills
    /// (meeting.rs, `fill_fields`); none for a page of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    /// The id of its sub-page holding the meeting's transcript, once made
    /// (meeting.rs, `put_transcript`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<String>,
}

/// A collection as `query_collection` describes it: its id and its
/// properties, the fields of its rows.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Collection {
    #[serde(rename = "collection_id")]
    pub id: String,
    pub properties: Vec<Property>,
}

/// A property of a collection: its name, its type (`text`, `date`,
/// `select`…) and, for a select, its options.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Property {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

impl Collection {
    /// Its first date property: the meeting's date goes there.
    pub fn date(&self) -> Option<&Property> {
        self.properties.iter().find(|p| p.kind == "date")
    }
}

/// The rows a query found: the first ones, and how many match in all.
#[derive(Clone, Debug, Deserialize)]
pub struct Rows {
    pub total_rows: usize,
    pub rows: Vec<Row>,
}

/// A row, its properties as text by name.
#[derive(Clone, Debug, Deserialize)]
pub struct Row {
    pub page_id: String,
    pub url: String,
    pub properties: serde_json::Map<String, serde_json::Value>,
}

impl Row {
    /// Its title (the `title` property, "Name" unless renamed).
    pub fn title(&self, collection: &Collection) -> String {
        collection
            .properties
            .iter()
            .find(|p| p.kind == "title")
            .and_then(|p| self.properties.get(&p.name))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
    }
}

/// The collection logbook makes for a year's meetings when the parent page
/// shows none to copy: what Ask filters and sorts by (client ask.rs).
/// "Date" holds the start with its time and zone: no field for the time.
pub const MEETINGS: &[(&str, &str)] = &[
    ("Date", "date"),
    ("Duration (min)", "number"),
    ("Project", "select"),
    ("Topics", "multi_select"),
    ("People", "text"),
    ("Summary", "text"),
];

/// A page as `list_pages` lists it: a page, or a collection
/// (`collection`, `inline_collection`).
#[derive(Clone, Debug, Deserialize)]
pub struct Listed {
    pub page_id: String,
    pub title: String,
    pub url: String,
    #[serde(default, rename = "type")]
    pub kind: String,
}

/// What a new collection is made from.
pub enum Shape<'a> {
    /// Another collection's properties and views.
    Like(&'a str),
    Properties(&'a [Property]),
}

/// The title of a year's collection of meetings.
pub fn year_title(year: i32) -> String {
    format!("Logbook {year}")
}

/// The year a collection titled "Logbook <year>" holds (any case).
pub fn year_of(title: &str) -> Option<i32> {
    let (name, year) = title.trim().rsplit_once(' ')?;
    if !name.trim().eq_ignore_ascii_case("logbook") || year.len() != 4 {
        return None;
    }
    year.parse().ok()
}

/// The collections of `listed`, the newest year first, then the others
/// (one made before there were years) in their order on the page.
pub fn shelf(listed: Vec<Listed>) -> Vec<Listed> {
    let mut shelf: Vec<Listed> = listed
        .into_iter()
        .filter(|l| l.kind == "collection" || l.kind == "inline_collection")
        .collect();
    shelf.sort_by_key(|l| std::cmp::Reverse(year_of(&l.title)));
    shelf
}

/// The properties of a collection logbook makes with no other to copy:
/// `MEETINGS`. The title property is made by brainy itself.
pub fn meetings_properties() -> Vec<Property> {
    MEETINGS
        .iter()
        .map(|(name, kind)| Property {
            name: name.to_string(),
            kind: kind.to_string(),
            options: Vec::new(),
        })
        .collect()
}

/// What `search` found: the pages, best first, and why it searched by
/// words only, if it did.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Found {
    pub results: Vec<Hit>,
    #[serde(default)]
    pub note: Option<String>,
}

/// A page `search` found, with the words around its best match.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Hit {
    pub page_id: String,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub snippet: String,
    /// The collection it is a row of, if any.
    #[serde(default)]
    pub row_of: Option<RowOf>,
}

/// The collection a page found is a row of.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RowOf {
    pub collection_id: String,
}

#[derive(Deserialize)]
struct Blocks {
    blocks: Vec<Block>,
}

#[derive(Deserialize)]
struct Block {
    block_id: String,
    /// The block's own Markdown, without nested blocks.
    #[serde(default)]
    markdown: String,
    /// 0 for the page's own blocks.
    #[serde(default)]
    depth: u32,
}

#[derive(Deserialize)]
struct Inserted {
    block_ids: Vec<String>,
}

#[derive(Deserialize)]
struct Uploaded {
    block_id: String,
}

impl Brainy {
    pub fn new(url: &str, auth: Auth) -> Result<Self> {
        Ok(Self {
            base: base_url(url),
            auth,
            http: crate::remote::http_builder().build()?,
        })
    }

    /// Sends the request `build` makes with the bearer token; once more
    /// with a renewed one when brainy refuses a grant's (401): its access
    /// token may have expired early, or another process renewed it.
    async fn authorized(
        &self,
        build: impl Fn() -> reqwest::RequestBuilder,
        url: &str,
    ) -> Result<reqwest::Response> {
        let bearer = self.auth.bearer().await?;
        let response = build()
            .bearer_auth(&bearer)
            .send()
            .await
            .with_context(|| format!("could not reach {url}"))?;
        if response.status() != reqwest::StatusCode::UNAUTHORIZED {
            return Ok(response);
        }
        match self.auth.refreshed(&bearer).await? {
            Some(fresh) => build()
                .bearer_auth(&fresh)
                .send()
                .await
                .with_context(|| format!("could not reach {url}")),
            None => Ok(response),
        }
    }

    /// Whether brainy answers and the token opens it: its workspaces read.
    pub async fn check(&self) -> Result<()> {
        let _: serde_json::Value = self
            .send(Method::GET, "/api/v1/workspaces", &serde_json::Value::Null)
            .await?;
        Ok(())
    }

    /// Pages the token's owner can read that match `query`, best first:
    /// by words, and by meaning when brainy has an embedding model
    /// (its `search`). `space`: only the pages under that top-level page;
    /// brainy refuses (400) a page that is not top-level.
    pub async fn search(&self, query: &str, space: Option<&str>, limit: u32) -> Result<Found> {
        let mut params = vec![("query", query.to_string()), ("limit", limit.to_string())];
        if let Some(space) = space {
            params.push(("space_id", space.to_string()));
        }
        let path = "/api/v1/search";
        let url = reqwest::Url::parse_with_params(&format!("{}{path}", self.base), &params)
            .with_context(|| format!("{} is not an address", self.base))?;
        let response = self
            .authorized(|| self.http.get(url.clone()), url.as_str())
            .await?;
        answer(response, &Method::GET, path).await
    }

    /// The page as Markdown (`fetch_page`): a header with its id, address
    /// and workspace, then its blocks.
    pub async fn fetch_page(&self, page: &str) -> Result<String> {
        let path = format!("/api/v1/pages/{page}");
        let url = format!("{}{path}", self.base);
        let response = self.authorized(|| self.http.get(&url), &url).await?;
        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            return Err(HttpStatus {
                status: status.as_u16(),
                message: format!("brainy answered {status} to GET {path}: {}", text.trim()),
            }
            .into());
        }
        Ok(response.text().await?)
    }

    /// Creates the page under `parent` (a page id), or at the top of the
    /// token owner's default workspace.
    /// Under a page, or as a row of a collection with `properties` (by
    /// name, as `query_collection` names them).
    pub async fn create_page(
        &self,
        title: &str,
        parent: Option<&str>,
        markdown: &str,
        properties: Option<&serde_json::Value>,
    ) -> Result<Page> {
        self.create("🎙️", title, parent, markdown, properties).await
    }

    /// An empty page under `parent`, the meeting's page, for its
    /// transcript: its id. brainy shows it as a link at the end of the
    /// meeting's page.
    pub async fn create_transcript_page(&self, title: &str, parent: &str) -> Result<String> {
        Ok(self.create("📜", title, Some(parent), "", None).await?.id)
    }

    async fn create(
        &self,
        icon: &str,
        title: &str,
        parent: Option<&str>,
        markdown: &str,
        properties: Option<&serde_json::Value>,
    ) -> Result<Page> {
        let mut parts = split(markdown, PART).into_iter();
        let mut body =
            json!({ "title": title, "icon": icon, "content": parts.next().unwrap_or("") });
        if let Some(parent) = parent {
            body["parent_id"] = json!(parent);
        }
        if let Some(properties) = properties {
            body["properties"] = properties.clone();
        }
        let created: Created = self.send(Method::POST, "/api/v1/pages", &body).await?;
        let page = Page {
            id: created.page_id,
            url: created.url,
            collection: None,
            transcript: None,
        };
        for part in parts {
            self.append(&page.id, part).await?;
        }
        Ok(page)
    }

    /// The page's content replaced by `markdown`: its blocks deleted (they
    /// stay in its history), then the Markdown added in parts. Sub-pages
    /// under it go too.
    pub async fn replace_content(&self, page: &str, markdown: &str) -> Result<()> {
        let ids: Vec<String> = self
            .blocks(page)
            .await?
            .into_iter()
            .filter(|b| b.depth == 0)
            .map(|b| b.block_id)
            .collect();
        for chunk in ids.chunks(200) {
            let _: serde_json::Value = self
                .send(
                    Method::POST,
                    "/api/v1/blocks/delete",
                    &json!({ "block_ids": chunk }),
                )
                .await?;
        }
        self.append(page, markdown).await
    }

    /// The collection `page` is, or the one it shows; none when it shows
    /// none. A page showing several is an error that lists them: the
    /// settings must name one.
    pub async fn collection_of(&self, page: &str) -> Result<Option<Collection>> {
        let path = format!("/api/v1/collections/{page}/query");
        match self.send(Method::POST, &path, &json!({ "limit": 1 })).await {
            Ok(collection) => Ok(Some(collection)),
            Err(e)
                if e.downcast_ref::<HttpStatus>().is_some_and(|h| {
                    h.status == 400 && h.message.contains("shows no collection")
                }) =>
            {
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// The collections `parent` shows or holds, the newest year first
    /// (`shelf`); none when it is a collection itself, or shows none.
    pub async fn shelf(&self, parent: &str) -> Result<Vec<Listed>> {
        let listed: Vec<Listed> = self
            .send(
                Method::GET,
                &format!("/api/v1/pages?parent_id={parent}"),
                &serde_json::Value::Null,
            )
            .await?;
        Ok(shelf(listed))
    }

    /// Every collection of the meetings under `parent`, the newest year
    /// first: those it shows or holds, or `parent` itself when it is one.
    /// None when there is none yet.
    pub async fn meeting_collections(&self, parent: &str) -> Result<Vec<Collection>> {
        let shelf = self.shelf(parent).await?;
        if shelf.is_empty() {
            return Ok(self.collection_of(parent).await?.into_iter().collect());
        }
        let mut collections = Vec::new();
        for listed in shelf {
            if let Some(collection) = self.collection_of(&listed.page_id).await? {
                collections.push(collection);
            }
        }
        Ok(collections)
    }

    /// A collection shown in `parent`'s text, with `properties` (name,
    /// type, options), or `like` another: its properties and views, with
    /// no rows (brainy's `create_collection`, `like`); its id.
    pub async fn create_collection(
        &self,
        parent: &str,
        title: &str,
        shape: Shape<'_>,
    ) -> Result<String> {
        #[derive(Deserialize)]
        struct Made {
            collection_id: String,
        }
        // No icon: brainy refuses one on an inline collection.
        let mut body = json!({ "title": title, "inline": true, "parent_id": parent });
        match shape {
            Shape::Like(collection) => body["like"] = json!(collection),
            Shape::Properties(properties) => {
                let specs: Vec<_> = properties
                    .iter()
                    .map(|p| {
                        let mut spec = json!({ "name": p.name, "type": p.kind });
                        if !p.options.is_empty() {
                            spec["options"] = json!(p.options);
                        }
                        spec
                    })
                    .collect();
                body["properties"] = json!(specs);
            }
        }
        let made: Made = self
            .send(Method::POST, "/api/v1/collections", &body)
            .await?;
        Ok(made.collection_id)
    }

    /// Turns an inline collection into a sub-page of the page it is in,
    /// linked where it was: its id, rows and views stay.
    pub async fn make_collection_page(&self, collection: &str) -> Result<()> {
        let _: serde_json::Value = self
            .send(
                Method::POST,
                &format!("/api/v1/collections/{collection}/make-page"),
                &serde_json::Value::Null,
            )
            .await?;
        Ok(())
    }

    /// Moves `block` (an inline collection too) right before `before`, in
    /// the page that holds it.
    pub async fn move_before(&self, block: &str, before: &str) -> Result<()> {
        let _: serde_json::Value = self
            .send(
                Method::POST,
                &format!("/api/v1/blocks/{block}/move"),
                &json!({ "before_block_id": before }),
            )
            .await?;
        Ok(())
    }

    /// The rows of `collection` that `query` finds (`filters`, `match`,
    /// `sort`, `limit` as `query_collection` takes them).
    pub async fn query(&self, collection: &str, query: &serde_json::Value) -> Result<Rows> {
        self.send(
            Method::POST,
            &format!("/api/v1/collections/{collection}/query"),
            query,
        )
        .await
    }

    /// New options of select and multi-select properties, by name.
    pub async fn add_options(
        &self,
        collection: &str,
        options: &std::collections::BTreeMap<String, Vec<String>>,
    ) -> Result<()> {
        let _: serde_json::Value = self
            .send(
                Method::POST,
                &format!("/api/v1/collections/{collection}/extend"),
                &json!({ "options": options }),
            )
            .await?;
        Ok(())
    }

    /// Sets properties of a row, by name; the others stay.
    pub async fn set_properties(&self, page: &str, properties: &serde_json::Value) -> Result<()> {
        let _: serde_json::Value = self
            .send(
                Method::PATCH,
                "/api/v1/rows",
                &json!({ "rows": [{ "page_id": page, "properties": properties }] }),
            )
            .await?;
        Ok(())
    }

    /// The id of the page `reference` names: its id, its address (as the
    /// browser shows it, `…/w/<workspace>/<page>`), or its path of titles
    /// from the top of the default workspace, "Engineering/Meetings" (any
    /// case). A title that matches no page or more than one is an error
    /// that lists what is there, so a meeting never lands somewhere else.
    pub async fn resolve_page(&self, reference: &str) -> Result<String> {
        let reference = reference.trim();
        if is_id(reference) {
            return Ok(reference.to_string());
        }
        if reference.starts_with("http://") || reference.starts_with("https://") {
            return id_in_url(reference)
                .with_context(|| format!("{reference} is not the address of a brainy page"));
        }
        let mut parent: Option<Listed> = None;
        for name in reference
            .split('/')
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            let path = match &parent {
                Some(p) => format!("/api/v1/pages?parent_id={}", p.page_id),
                None => "/api/v1/pages".to_string(),
            };
            let pages: Vec<Listed> = self
                .send(Method::GET, &path, &serde_json::Value::Null)
                .await?;
            let under = parent
                .as_ref()
                .map_or("the top of your workspace".to_string(), |p| {
                    format!("\"{}\"", p.title)
                });
            parent = Some(pick(pages, name).map_err(|e| e.context(format!("under {under}")))?);
        }
        Ok(parent.context("--parent names no page")?.page_id)
    }

    /// Adds Markdown at the end of the page.
    pub async fn append(&self, page: &str, markdown: &str) -> Result<()> {
        let path = format!("/api/v1/pages/{page}/append");
        for part in split(markdown, PART) {
            if part.trim().is_empty() {
                continue;
            }
            let _: serde_json::Value = self
                .send(Method::POST, &path, &json!({ "content": part }))
                .await?;
        }
        Ok(())
    }

    async fn blocks(&self, page: &str) -> Result<Vec<Block>> {
        let blocks: Blocks = self
            .send(
                Method::GET,
                &format!("/api/v1/pages/{page}/blocks"),
                &serde_json::Value::Null,
            )
            .await?;
        Ok(blocks.blocks)
    }

    /// The id of the page's first block: the header.
    pub async fn first_block(&self, page: &str) -> Result<String> {
        let blocks = self.blocks(page).await?;
        let first = blocks
            .into_iter()
            .next()
            .context("the page has no blocks")?;
        Ok(first.block_id)
    }

    async fn update_block(&self, block: &str, markdown: &str) -> Result<()> {
        let _: serde_json::Value = self
            .send(
                Method::PATCH,
                &format!("/api/v1/blocks/{block}"),
                &json!({ "content": markdown }),
            )
            .await?;
        Ok(())
    }

    /// Inserts Markdown right before a block (a sub-page too); the new
    /// top-level blocks' ids.
    pub async fn insert_before(&self, block: &str, markdown: &str) -> Result<Vec<String>> {
        let inserted: Inserted = self
            .send(
                Method::POST,
                "/api/v1/blocks",
                &json!({ "content": markdown, "before_block_id": block }),
            )
            .await?;
        Ok(inserted.block_ids)
    }

    /// Inserts Markdown right after a block; the new top-level blocks' ids.
    pub async fn insert_after(&self, block: &str, markdown: &str) -> Result<Vec<String>> {
        let mut after = block.to_string();
        let mut ids = Vec::new();
        for part in split(markdown, PART) {
            if part.trim().is_empty() {
                continue;
            }
            let inserted: Inserted = self
                .send(
                    Method::POST,
                    "/api/v1/blocks",
                    &json!({ "content": part, "after_block_id": after }),
                )
                .await?;
            if let Some(last) = inserted.block_ids.last() {
                after = last.clone();
            }
            ids.extend(inserted.block_ids);
        }
        Ok(ids)
    }

    /// `insert_after`, with the screenshots the Markdown shows (shots.rs)
    /// uploaded from `images` as image blocks in their places. One whose
    /// file is gone is left out with a warning.
    pub async fn insert_with_images(
        &self,
        block: &str,
        markdown: &str,
        images: &Path,
    ) -> Result<Vec<String>> {
        let mut after = block.to_string();
        let mut ids = Vec::new();
        for piece in shots::pieces(markdown) {
            let added = match piece {
                Piece::Text(text) => self.insert_after(&after, &text).await?,
                Piece::Image { name, caption } => {
                    let path = images.join(&name);
                    let Ok(data) = std::fs::read(&path) else {
                        tracing::warn!("the screenshot {} is gone", path.display());
                        continue;
                    };
                    vec![self.upload_image(&after, &data, &name, &caption).await?]
                }
            };
            if let Some(last) = added.last() {
                after = last.clone();
            }
            ids.extend(added);
        }
        Ok(ids)
    }

    /// Uploads a PNG as an image block right after a block; its id.
    pub async fn upload_image(
        &self,
        after: &str,
        png: &[u8],
        name: &str,
        caption: &str,
    ) -> Result<String> {
        let mut body = json!({
            "data": base64::engine::general_purpose::STANDARD.encode(png),
            "name": name,
            "after_block_id": after,
        });
        if !caption.is_empty() {
            body["caption"] = json!(caption);
        }
        let uploaded: Uploaded = self.send(Method::POST, "/api/v1/images", &body).await?;
        Ok(uploaded.block_id)
    }

    /// Deletes blocks (they stay in the page's history); those already
    /// gone are not an error.
    pub async fn delete_blocks(&self, page: &str, ids: &[String]) -> Result<()> {
        let alive: Vec<String> = self
            .blocks(page)
            .await?
            .into_iter()
            .map(|b| b.block_id)
            .filter(|id| ids.contains(id))
            .collect();
        for chunk in alive.chunks(200) {
            let _: serde_json::Value = self
                .send(
                    Method::POST,
                    "/api/v1/blocks/delete",
                    &json!({ "block_ids": chunk }),
                )
                .await?;
        }
        Ok(())
    }

    /// Gives the page a new title; its blocks stay as they are.
    pub async fn rename_page(&self, page: &str, title: &str) -> Result<()> {
        let _: serde_json::Value = self
            .send(
                Method::PATCH,
                &format!("/api/v1/pages/{page}"),
                &json!({ "title": title }),
            )
            .await?;
        Ok(())
    }

    /// Gives the speaker labelled `from` the label `to` on the meeting's
    /// page: the heading line of each of its turns ("**from** · 00:04"),
    /// and its name in the header's list of speakers. Returns how many
    /// blocks changed.
    pub async fn rename_speaker(&self, page: &str, from: &str, to: &str) -> Result<usize> {
        let blocks = self.blocks(page).await?;
        let mut changed = 0;
        for (i, block) in blocks.iter().enumerate() {
            let renamed = if i == 0 {
                renamed_header(&block.markdown, from, to)
            } else if block.depth == 0 {
                renamed_turn(&block.markdown, from, to)
            } else {
                None
            };
            if let Some(markdown) = renamed {
                self.update_block(&block.block_id, &markdown).await?;
                changed += 1;
            }
        }
        Ok(changed)
    }

    async fn send<T: for<'de> Deserialize<'de>>(
        &self,
        method: Method,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<T> {
        let url = format!("{}{path}", self.base);
        let build = || {
            let request = self.http.request(method.clone(), &url);
            if body.is_null() {
                request
            } else {
                request.json(body)
            }
        };
        let response = self.authorized(build, &url).await?;
        answer(response, &method, path).await
    }
}

/// brainy's answer read as JSON, or its status as an `HttpStatus`.
async fn answer<T: for<'de> Deserialize<'de>>(
    response: reqwest::Response,
    method: &Method,
    path: &str,
) -> Result<T> {
    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        return Err(HttpStatus {
            status: status.as_u16(),
            message: format!(
                "brainy answered {status} to {method} {path}: {}",
                text.trim()
            ),
        }
        .into());
    }
    Ok(response.json().await?)
}

/// A turn's heading line with the speaker's new label, if it is `from`'s.
fn renamed_turn(markdown: &str, from: &str, to: &str) -> Option<String> {
    let prefix = format!("**{}** · ", escape(from));
    let rest = markdown.strip_prefix(&prefix)?;
    Some(format!("**{}** · {rest}", escape(to)))
}

/// The header ("Recorded … · 12 min · Marco, Speaker 2") with `from`
/// renamed in its list of speakers, the part after the last " · " of its
/// first line; listed once when `to` already was (two speakers made one).
fn renamed_header(markdown: &str, from: &str, to: &str) -> Option<String> {
    let (first, rest) = markdown.split_once('\n').unwrap_or((markdown, ""));
    let (head, list) = first.rsplit_once(" · ")?;
    let (from, to) = (escape(from), escape(to));
    let mut found = false;
    let mut names: Vec<String> = Vec::new();
    for n in list.split(", ") {
        let n = if n == from {
            found = true;
            to.clone()
        } else {
            n.to_string()
        };
        if !names.contains(&n) {
            names.push(n);
        }
    }
    if !found {
        return None;
    }
    let mut out = format!("{head} · {}", names.join(", "));
    if !rest.is_empty() {
        out.push('\n');
        out.push_str(rest);
    }
    Some(out)
}

/// A page id: a UUID, 8-4-4-4-12 hexadecimal digits.
fn is_id(text: &str) -> bool {
    text.len() == 36
        && text.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// The page id at the end of a page's address, `…/w/<workspace>/<page>`.
/// brainy's address from what a person pasted: its MCP endpoint (`…/mcp`,
/// or `…/api/mcp`, its address until 2026-12-03), an API path or a page's
/// address (`…/w/<workspace>/<page>`) are cut back to the address the app
/// is served at.
pub fn base_url(url: &str) -> String {
    let url = url.trim().split(['?', '#']).next().unwrap_or_default();
    let url = url.trim_end_matches('/');
    let start = url.find("://").map_or(0, |i| i + 3);
    let path = url[start..].find('/').map_or(url.len(), |i| start + i);
    let cut = ["/api", "/w"]
        .iter()
        .filter_map(|segment| {
            let at = url[path..].find(&format!("{segment}/")).or_else(|| {
                url[path..]
                    .ends_with(segment)
                    .then(|| url.len() - path - segment.len())
            })?;
            Some(path + at)
        })
        .min()
        .unwrap_or(url.len());
    // The MCP endpoint at the root, as brainy's Settings shows it: only as
    // the last segment, so a page or a path that merely contains it stays.
    let cut = if url[path..cut].ends_with("/mcp") {
        cut - "/mcp".len()
    } else {
        cut
    };
    url[..cut].to_string()
}

pub fn id_in_url(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next()?;
    let last = path.trim_end_matches('/').rsplit('/').next()?;
    is_id(last).then(|| last.to_string())
}

/// The one page titled `name`, any case.
fn pick(pages: Vec<Listed>, name: &str) -> Result<Listed> {
    let wanted = name.to_lowercase();
    let (mut matches, others): (Vec<Listed>, Vec<Listed>) = pages
        .into_iter()
        .partition(|p| p.title.to_lowercase() == wanted);
    match matches.len() {
        1 => Ok(matches.remove(0)),
        0 => {
            let titles: Vec<String> = others.iter().map(|p| format!("\"{}\"", p.title)).collect();
            if titles.is_empty() {
                bail!("no page is titled \"{name}\", and none is there")
            }
            bail!(
                "no page is titled \"{name}\"; there are {}",
                titles.join(", ")
            )
        }
        _ => {
            let urls: Vec<&str> = matches.iter().map(|p| p.url.as_str()).collect();
            bail!(
                "{} pages are titled \"{name}\": pass the address of one instead ({})",
                matches.len(),
                urls.join(", ")
            )
        }
    }
}

/// `text` in parts of at most `max` bytes, cut between paragraphs.
fn split(text: &str, max: usize) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    while rest.len() > max {
        // The longest prefix of at most `max` bytes that ends on a character.
        let limit = (0..=max)
            .rev()
            .find(|&i| rest.is_char_boundary(i))
            .unwrap_or(0);
        // A paragraph that fits may end with its "\n\n" just past the limit.
        let window = rest
            .get(..limit + 2)
            .or_else(|| rest.get(..limit + 1))
            .unwrap_or(&rest[..limit]);
        let cut = match window.rfind("\n\n") {
            Some(i) if i > 0 && i <= limit => i,
            _ => limit,
        };
        parts.push(&rest[..cut]);
        rest = rest[cut..].trim_start_matches('\n');
    }
    parts.push(rest);
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_speaker_is_renamed_in_its_turns_and_the_header() {
        assert_eq!(
            renamed_turn("**Speaker 2** · 00:04", "Speaker 2", "Luca").as_deref(),
            Some("**Luca** · 00:04")
        );
        assert_eq!(
            renamed_turn("**Speaker 22** · 00:04", "Speaker 2", "Luca"),
            None
        );
        assert_eq!(renamed_turn("Speaker 2 said so", "Speaker 2", "Luca"), None);
        assert_eq!(
            renamed_header(
                "Recorded 2026-10-27 09:15 · 12 min · Marco, Speaker 2, Speaker 3 (Luca?)",
                "Speaker 3 (Luca?)",
                "Luca"
            )
            .as_deref(),
            Some("Recorded 2026-10-27 09:15 · 12 min · Marco, Speaker 2, Luca")
        );
        assert_eq!(
            renamed_header("Recorded … · 1 min · Marco", "Anna", "Bo"),
            None
        );
        assert_eq!(
            renamed_header(
                "Recorded … · 1 min · Marco, Speaker 1, Anna",
                "Speaker 1",
                "Marco"
            )
            .as_deref(),
            Some("Recorded … · 1 min · Marco, Anna")
        );
    }

    #[test]
    fn long_text_is_cut_between_paragraphs() {
        let text = "aaaa\n\nbbbb\n\ncccc";
        assert_eq!(split(text, 11), vec!["aaaa\n\nbbbb", "cccc"]);
        assert_eq!(split("short", 100), vec!["short"]);
        // No paragraph to cut at, and a character across the limit.
        assert_eq!(split("perché", 6), vec!["perch", "é"]);
    }

    #[test]
    fn the_address_is_cut_back_to_brainy_itself() {
        let base = "https://brainy.example.com";
        for pasted in [
            "https://brainy.example.com",
            "https://brainy.example.com/",
            " https://brainy.example.com/api/mcp ",
            "https://brainy.example.com/api/mcp/",
            "https://brainy.example.com/mcp",
            "https://brainy.example.com/mcp/",
            "https://brainy.example.com/api",
            "https://brainy.example.com/api/v1/workspaces?x=1",
            "https://brainy.example.com/w/abc/def#b",
        ] {
            assert_eq!(base_url(pasted), base, "{pasted}");
        }
        // A brainy served under a path keeps it; a segment that only
        // starts with "api" or "w" is not cut.
        assert_eq!(
            base_url("https://x.org/brainy/api/mcp"),
            "https://x.org/brainy"
        );
        assert_eq!(base_url("https://x.org/brainy/mcp"), "https://x.org/brainy");
        assert_eq!(base_url("https://mcp"), "https://mcp");
        assert_eq!(base_url("https://x.org/mcpx"), "https://x.org/mcpx");
        assert_eq!(base_url("https://x.org/apis"), "https://x.org/apis");
        assert_eq!(
            base_url("http://localhost:3000/wiki"),
            "http://localhost:3000/wiki"
        );
    }

    const ID: &str = "0b5c6a1e-3f2d-4c8b-9a7e-1d2f3a4b5c6d";

    #[test]
    fn a_page_is_found_by_its_id_or_its_address() {
        assert!(is_id(ID));
        assert!(!is_id("Meetings"));
        assert!(!is_id(&ID.replace('-', "x")));
        let url = format!("https://brainy.example.com/w/{ID}/{ID}");
        assert_eq!(id_in_url(&url).as_deref(), Some(ID));
        assert_eq!(id_in_url(&format!("{url}/?x=1#b")).as_deref(), Some(ID));
        assert_eq!(id_in_url("https://brainy.example.com/w/"), None);
    }

    fn listed(title: &str, n: u8) -> Listed {
        Listed {
            page_id: format!("id{n}"),
            title: title.into(),
            url: format!("https://b/w/x/id{n}"),
            kind: "page".into(),
        }
    }

    fn shown(title: &str, n: u8) -> Listed {
        Listed {
            kind: "inline_collection".into(),
            ..listed(title, n)
        }
    }

    #[test]
    fn a_year_is_read_from_its_collection_title() {
        assert_eq!(year_of(&year_title(2027)), Some(2027));
        assert_eq!(year_of(" logbook 2026 "), Some(2026));
        assert_eq!(year_of("Transcript"), None);
        assert_eq!(year_of("Logbook"), None);
        assert_eq!(year_of("Meetings 2026"), None);
        assert_eq!(year_of("Logbook 26"), None);
    }

    #[test]
    fn the_shelf_holds_collections_the_newest_year_first() {
        let shelf = shelf(vec![
            shown("Transcript", 1),
            listed("Logbook 2025", 2),
            shown("Logbook 2026", 3),
            Listed {
                kind: "collection".into(),
                ..listed("Logbook 2027", 4)
            },
        ]);
        let titles: Vec<&str> = shelf.iter().map(|l| l.title.as_str()).collect();
        // A page titled like a year is no collection; one made before the
        // years comes last.
        assert_eq!(titles, ["Logbook 2027", "Logbook 2026", "Transcript"]);
    }

    #[test]
    fn a_title_names_exactly_one_page() {
        let pages = vec![listed("Meetings", 1), listed("Notes", 2)];
        assert_eq!(pick(pages, "meetings").unwrap().page_id, "id1");
        let missing = pick(vec![listed("Notes", 2)], "Meetings").unwrap_err();
        assert!(missing.to_string().contains("\"Notes\""));
        let twice = pick(
            vec![listed("Meetings", 1), listed("meetings", 2)],
            "Meetings",
        );
        assert!(twice.unwrap_err().to_string().contains("https://b/w/x/id2"));
    }
}

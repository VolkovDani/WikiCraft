//! Notion "HTML" exports through the folder importer.

mod common;

use std::io::Write;

use serde_json::{Value, json};

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in files {
        w.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

async fn upload(app: &common::TestApp, c: &reqwest::Client, space: &str, data: Vec<u8>) -> Value {
    let form =
        reqwest::multipart::Form::new().text("spaceKey", space.to_string()).part("file", reqwest::multipart::Part::bytes(data).file_name("notion-html.zip"));
    let r = c.post(app.url("/imports/markdown")).multipart(form).send().await.unwrap();
    assert_eq!(r.status(), 201, "{}", r.text().await.unwrap());
    r.json().await.unwrap()
}

/// The ids of the pages of a space by title (each title once).
async fn pages(app: &common::TestApp, c: &reqwest::Client, space: &str) -> std::collections::HashMap<String, String> {
    let (_, tree) = app.get(c, &format!("/spaces/{space}/tree")).await;
    let nodes = tree["nodes"].as_array().unwrap();
    let ids: std::collections::HashMap<String, String> =
        nodes.iter().map(|n| (n["title"].as_str().unwrap().to_string(), n["id"].as_str().unwrap().to_string())).collect();
    assert_eq!(ids.len(), nodes.len(), "every title once: {tree}");
    ids
}

/// A page as Notion's HTML export writes it.
fn page(title: &str, properties: &str, body: &str, comments: &str) -> String {
    let comments = if comments.is_empty() {
        String::new()
    } else {
        format!(
            "<hr/><details open=\"\" style=\"padding-top:1em\"><summary style=\"font-weight:600\">Page comments</summary><div class=\"indented\">{comments}</div></details>"
        )
    };
    let properties = if properties.is_empty() { String::new() } else { format!("<table class=\"properties\"><tbody>{properties}</tbody></table>") };
    format!(
        "<html><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=utf-8\"/><title>{title}</title><style>p {{ margin: 0 }}</style></head><body>\
         <article id=\"0\" class=\"page sans\"><header><h1 class=\"page-title\" dir=\"auto\">{title}</h1><p class=\"page-description\" dir=\"auto\"></p>{properties}</header>\
         <div class=\"page-body\">{body}</div></article><span class=\"sans\" style=\"font-size:14px;padding-top:2em\">{comments}</span></body></html>"
    )
}

/// One comment; `body` is what follows its author line.
fn comment(name: &str, time: &str, body: &str) -> String {
    let initial = &name[..1];
    format!(
        "<li><div><span class=\"user\" style=\"padding:0.2em\"><span class=\"icon text-icon user-icon\"><span class=\"user-icon-inner\">{initial}</span></span>\
         <span><b>{name}</b> <time style=\"font-size:0.8em\">{time}</time></span></span></div>{body}</li>"
    )
}

fn sample_with_comments() -> Vec<u8> {
    let id = "1".repeat(32);
    let first = comment(
        "Ada Example",
        "Oct 13, 2026, 11:30 AM",
        "<div style=\"padding:0.2em\">The plan is ready.<br/>Please read it, <span class=\"user\">@Ben Sample</span></div>\
         <div style=\"padding:0.3em\"><a href=\"Launch/Plan.docx\" class=\"url-value\">Plan.docx</a><a href=\"Launch/budget.pdf\" class=\"url-value\">budget.pdf</a></div>",
    );
    let reply = comment("Ben Sample", "Oct 14, 2026, 9:05 PM", "<div style=\"padding:0.2em\">Looks good</div><div style=\"padding:0.3em\"></div>");
    let second = comment("Ada Example", "Oct 15, 2026, 8:00 AM", "<div style=\"padding:0.2em\">Another topic</div><div style=\"padding:0.3em\"></div>");
    let html = page(
        "Launch",
        "",
        "<p>Body text</p>",
        &format!("<div><ul class=\"toggle\">{first}{reply}</ul></div><hr/><div><ul class=\"toggle\">{second}</ul></div><hr/>"),
    );
    zip(&[(&format!("Launch {id}.html"), html.as_bytes()), ("Launch/Plan.docx", b"PK not really a Word file"), ("Launch/budget.pdf", b"%PDF-1.4 budget")])
}

#[tokio::test(flavor = "multi_thread")]
async fn page_comments_keep_authors_times_replies_and_files() {
    let app = common::spawn().await;
    let owner = app.setup().await;
    app.post(&owner, "/spaces", json!({"key": "NHTML", "name": "From Notion"})).await;
    // Notion writes the times of whoever exports, without a zone: the importing user's applies
    sqlx::query("UPDATE users SET timezone = 'Europe/Zurich'").execute(&app.state.db).await.unwrap();
    let res = upload(&app, &owner, "NHTML", sample_with_comments()).await;
    assert_eq!(res["pages"], 1, "a Word file in a comment is a file, not a page: {res}");
    assert_eq!(res["attachments"], 2, "{res}");
    let id = pages(&app, &owner, "NHTML").await["Launch"].clone();

    // the comments are no longer part of the text
    let (_, p) = app.get(&owner, &format!("/pages/{id}")).await;
    let s = p["content"].to_string();
    assert!(s.contains("Body text"), "{s}");
    for unwanted in ["Page comments", "Ada Example", "Looks good", "Plan.docx"] {
        assert!(!s.contains(unwanted), "{unwanted} in the text: {s}");
    }

    let (_, comments) = app.get(&owner, &format!("/pages/{id}/comments")).await;
    let c = comments.as_array().unwrap();
    assert_eq!(c.len(), 3, "{comments}");
    assert_eq!(c[0]["authorName"], "Ada Example");
    assert_eq!(c[0]["createdAt"], "2026-10-13T09:30:00Z");
    let s = c[0]["content"].to_string();
    assert!(s.contains("The plan is ready.") && s.contains("@Ben Sample") && s.contains("\"hardBreak\""), "{s}");
    assert_eq!(s.matches("/api/attachments/").count(), 2, "{s}");
    assert_eq!(c[0]["content"]["content"].as_array().unwrap().len(), 3, "each file in a line of its own: {s}");
    assert_eq!((&c[1]["authorName"], &c[1]["parentId"]), (&json!("Ben Sample"), &c[0]["id"]));
    assert_eq!((&c[2]["authorName"], &c[2]["parentId"]), (&json!("Ada Example"), &Value::Null));
    assert_eq!(c[0]["authorId"], c[2]["authorId"], "one account per person");

    // the authors can't sign in, like those of a Confluence import, and are found again
    let count = "SELECT count(*) FROM users WHERE status = 'placeholder' AND external_ref LIKE 'notion:%'";
    assert_eq!(sqlx::query_scalar::<_, i64>(count).fetch_one(&app.state.db).await.unwrap(), 2);
    app.post(&owner, "/spaces", json!({"key": "AGAIN", "name": "Again"})).await;
    upload(&app, &owner, "AGAIN", sample_with_comments()).await;
    assert_eq!(sqlx::query_scalar::<_, i64>(count).fetch_one(&app.state.db).await.unwrap(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_administrators_import_comments_in_the_name_of_others() {
    let app = common::spawn().await;
    let owner = app.setup().await;
    let (eve, _) = app.user(&owner, "eve@acme.test", "member").await;
    assert_eq!(app.post(&eve, "/spaces", json!({"key": "EVE", "name": "Eve's"})).await.0, 201);
    upload(&app, &eve, "EVE", sample_with_comments()).await;
    let id = pages(&app, &eve, "EVE").await["Launch"].clone();
    let (_, comments) = app.get(&eve, &format!("/pages/{id}/comments")).await;
    let c = comments.as_array().unwrap();
    assert_eq!(c.len(), 3, "{comments}");
    for (c, first_line) in c.iter().zip(["Ada Example, Oct 13, 2026, 11:30 AM", "Ben Sample, Oct 14, 2026, 9:05 PM", "Ada Example, Oct 15, 2026, 8:00 AM"]) {
        assert_eq!(c["authorName"], "eve", "{c}");
        assert_eq!(c["content"]["content"][0]["content"][0]["text"], first_line, "{c}");
    }
    assert_eq!(c[1]["parentId"], c[0]["id"]);
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM users WHERE status = 'placeholder'").fetch_one(&app.state.db).await.unwrap(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn files_of_a_database_row_are_attached_to_its_page() {
    let app = common::spawn().await;
    let owner = app.setup().await;
    app.post(&owner, "/spaces", json!({"key": "ROWS", "name": "Rows"})).await;
    let (db, row) = ("a".repeat(32), "b".repeat(32));
    let properties = "<tr class=\"property-row property-row-select\"><th>State</th><td><span class=\"selected-value\">Open</span></td></tr>\
        <tr class=\"property-row property-row-file\"><th><span class=\"icon property-icon\"><img src=\"https://notion.example/icons/attachment_gray.svg\"/></span>Files</th><td><span style=\"margin-right:6px\"><a href=\"Pump/Report.docx\">Report.docx</a></span></td></tr>";
    let html = page("Pump", properties, "<p>Notes</p>", "");
    let data = zip(&[
        (&format!("Parts {db}.csv"), b"Name,State,Files\nPump,Open,Parts/Pump/Report.docx\n"),
        (&format!("Parts/Pump {row}.html"), html.as_bytes()),
        ("Parts/Pump/Report.docx", b"PK not really a Word file"),
    ]);
    let res = upload(&app, &owner, "ROWS", data).await;
    assert_eq!(res["pages"], 2, "the database and its row: {res}");
    let ids = pages(&app, &owner, "ROWS").await;
    let (_, p) = app.get(&owner, &format!("/pages/{}", ids["Pump"])).await;
    let s = p["content"].to_string();
    assert!(s.contains("Notes") && s.contains("Report.docx") && s.contains("/api/attachments/"), "{s}");
    assert!(!s.contains("notion.example"), "the picture of the column is not content: {s}");
    let (_, props) = app.get(&owner, &format!("/pages/{}/properties", ids["Pump"])).await;
    assert!(props.to_string().contains("Open"), "{props}");
}

#[tokio::test(flavor = "multi_thread")]
async fn cover_pictures_are_kept() {
    let app = common::spawn().await;
    let owner = app.setup().await;
    app.post(&owner, "/spaces", json!({"key": "COVER", "name": "Covers"})).await;
    let with_cover = |title: &str, src: &str| {
        page(title, "", "<p>Text</p>", "")
            .replace("<header>", &format!("<header><img class=\"page-cover-image\" src=\"{src}\" style=\"object-position:center 70%\"/>"))
    };
    let own = with_cover("Own", "Own/hills%20big.png");
    let gallery = with_cover("Gallery", "https://notion.example/images/page-cover/sample.jpg");
    let unusable = with_cover("Unusable", "javascript:alert(1)");
    let data = zip(&[
        ("Own.html", own.as_bytes()),
        ("Own/hills big.png", b"\x89PNG\r\n\x1a\ncover"),
        ("Gallery.html", gallery.as_bytes()),
        ("Unusable.html", unusable.as_bytes()),
    ]);
    let res = upload(&app, &owner, "COVER", data).await;
    assert_eq!(res["attachments"], 1, "{res}");
    let ids = pages(&app, &owner, "COVER").await;
    let mut covers = Vec::new();
    for title in ["Own", "Gallery", "Unusable"] {
        let (_, p) = app.get(&owner, &format!("/pages/{}", ids[title])).await;
        assert!(!p["content"].to_string().contains("\"image\""), "the cover is not in the text: {p}");
        covers.push(p["cover"].clone());
    }
    let own = covers[0].as_str().unwrap();
    assert!(own.starts_with("/api/attachments/") && own.ends_with("/content"), "{own}");
    assert_eq!(covers[1], "https://notion.example/images/page-cover/sample.jpg");
    assert_eq!(covers[2], Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_and_databases_own_the_folder_with_their_name() {
    let app = common::spawn().await;
    let owner = app.setup().await;
    app.post(&owner, "/spaces", json!({"key": "TREE", "name": "Tree"})).await;
    let id = |c: &str| c.repeat(32);
    // newer exports have the id in the names of the files only
    let guide = page("Guide", "", &format!("<p>How it works: <a href=\"Guide/Setup%20{}.html\">Setup</a></p>", id("2")), "");
    // two pages of one title share a folder: it belongs to the one that links to its content
    let other = page("Guide", "", "<p>Another one</p>", "");
    let setup = page("Setup", "", "<p>Steps</p>", "");
    let data = zip(&[
        (&format!("Guide {}.html", id("1")), other.as_bytes()),
        (&format!("Guide {}.html", id("3")), guide.as_bytes()),
        (&format!("Guide/Setup {}.html", id("2")), setup.as_bytes()),
    ]);
    let res = upload(&app, &owner, "TREE", data).await;
    assert_eq!(res["pages"], 3, "no page of its own for the folder: {res}");
    let (_, tree) = app.get(&owner, "/spaces/TREE/tree").await;
    let setup = tree["nodes"].as_array().unwrap().iter().find(|n| n["title"] == "Setup").unwrap().clone();
    let (_, parent) = app.get(&owner, &format!("/pages/{}", setup["parentId"].as_str().unwrap())).await;
    assert!(parent["content"].to_string().contains("How it works"), "{parent}");
}

#[tokio::test(flavor = "multi_thread")]
async fn rows_of_one_title_get_their_own_properties() {
    let app = common::spawn().await;
    let owner = app.setup().await;
    app.post(&owner, "/spaces", json!({"key": "SAME", "name": "Same"})).await;
    let row = |state: &str| {
        let properties = format!(
            "<tr class=\"property-row property-row-status\"><th><span class=\"icon property-icon\"><img src=\"https://notion.example/icons/burst_gray.svg\"/></span>State</th>\
             <td><span class=\"status-value\"><div class=\"status-dot\"></div>{state}</span></td></tr>\
             <tr class=\"property-row property-row-multi_select\"><th>Tags</th><td><span class=\"selected-value\">pump</span><span class=\"selected-value\">{state} valve</span></td></tr>\
             <tr class=\"property-row property-row-checkbox\"><th>Paid</th><td><input type=\"checkbox\" class=\"checkbox checkbox-on\" disabled=\"\"/></td></tr>"
        );
        page("Check", &properties, &format!("<p>It is {state}</p>"), "")
    };
    let states = ["Open", "Done", "Late", "New", "Held"];
    let csv: String = states.iter().rev().map(|s| format!("Check,{s},\"pump, {s} valve\",Yes\n")).collect();
    let mut files = vec![(format!("Parts {}.csv", "a".repeat(32)), format!("Name,State,Tags,Paid\n{csv}"))];
    files.extend(states.iter().enumerate().map(|(i, s)| (format!("Parts/Check {}.html", i.to_string().repeat(32)), row(s))));
    let files: Vec<(&str, &[u8])> = files.iter().map(|(n, d)| (n.as_str(), d.as_bytes())).collect();
    upload(&app, &owner, "SAME", zip(&files)).await;
    let (_, tree) = app.get(&owner, "/spaces/SAME/tree").await;
    let mut seen = 0;
    for n in tree["nodes"].as_array().unwrap().iter().filter(|n| n["title"] == "Check") {
        let path = format!("/pages/{}", n["id"].as_str().unwrap());
        let text = app.get(&owner, &path).await.1["content"].to_string();
        let properties = app.get(&owner, &format!("{path}/properties")).await.1.to_string();
        let state = states.iter().find(|s| text.contains(&format!("It is {s}"))).unwrap();
        assert!(properties.contains(&format!("{state} valve")), "{text} {properties}");
        seen += 1;
    }
    assert_eq!(seen, states.len());
}

#[tokio::test(flavor = "multi_thread")]
async fn relations_lead_to_their_pages() {
    let app = common::spawn().await;
    let owner = app.setup().await;
    app.post(&owner, "/spaces", json!({"key": "NREL", "name": "Relations"})).await;
    let (tasks, projects) = ("a".repeat(32), "b".repeat(32));
    let (paint, plant, apollo) = ("c".repeat(32), "d".repeat(32), "e".repeat(32));
    let relation = |href: &str| {
        format!(
            "<tr class=\"property-row property-row-relation\"><th>Project</th><td><a href=\"{href}\"><span class=\"icon\"></span>Moon base</a></td></tr>\
             <tr class=\"property-row property-row-select\"><th>Status</th><td><span class=\"selected-value\">Open</span></td></tr>"
        )
    };
    let from_page = relation(&format!("../Projects/Moon%20base%20{apollo}.html"));
    let res = upload(
        &app,
        &owner,
        "NREL",
        zip(&[
            (&format!("Team/Tasks {tasks}.csv"), format!("Name,Project,Status\nPaint,Moon base (Team/Projects/Moon%20base%20{apollo}.html),Open\n").as_bytes()),
            (&format!("Team/Tasks/Paint {paint}.html"), page("Paint", &from_page, "<p>Blue</p>", "").as_bytes()),
            // a row that Notion leaves out of the CSV file
            (&format!("Team/Tasks/Plant {plant}.html"), page("Plant", &from_page, "<p>Green</p>", "").as_bytes()),
            (&format!("Team/Projects {projects}.csv"), b"Name,Status\nMoon base,Active\n"),
            (&format!("Team/Projects/Moon base {apollo}.html"), page("Moon base", "", "<p>Far away</p>", "").as_bytes()),
        ]),
    )
    .await;
    let ids = pages(&app, &owner, "NREL").await;
    for title in ["Paint", "Plant"] {
        let (_, p) = app.get(&owner, &format!("/pages/{}/properties", ids[title])).await;
        let project = p["properties"].as_array().unwrap().iter().find(|q| q["key"] == "Project").unwrap_or_else(|| panic!("{title}: {p} {res}")).clone();
        assert_eq!((&project["type"], &project["value"]), (&json!("page"), &json!(ids["Moon base"])), "{title}: {p}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn word_files_linked_outside_the_content_stay_pages() {
    let app = common::spawn().await;
    let owner = app.setup().await;
    app.post(&owner, "/spaces", json!({"key": "SITE", "name": "Site"})).await;
    let mut word = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in [
        (
            "[Content_Types].xml",
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        (
            "word/document.xml",
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Opening hours</w:t></w:r></w:p></w:body></w:document>"#,
        ),
    ] {
        word.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        word.write_all(data.as_bytes()).unwrap();
    }
    let word = word.finish().unwrap().into_inner();
    let html = "<html><head><title>Home</title></head><body><nav><a href=\"menu.docx\">Menu</a></nav><p>See <a href=\"linked.docx\">this</a></p>\
        <footer><a href=\"imprint.docx\">Imprint</a></footer></body></html>";
    let data = zip(&[("site/home.html", html.as_bytes()), ("site/menu.docx", &word), ("site/imprint.docx", &word), ("site/linked.docx", &word)]);
    let res = upload(&app, &owner, "SITE", data).await;
    assert_eq!(res["attachments"], 1, "the one the text links to: {res}");
    let ids = pages(&app, &owner, "SITE").await;
    assert!(ids.contains_key("menu") && ids.contains_key("imprint") && !ids.contains_key("linked"), "{ids:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_database_exported_twice_is_one_page() {
    let app = common::spawn().await;
    let owner = app.setup().await;
    app.post(&owner, "/spaces", json!({"key": "TWICE", "name": "Twice"})).await;
    let database = |title: &str, folder: &str| {
        let table = format!(
            "<div class=\"collection-content-wrapper\"><table class=\"collection-content\"><thead><tr><th>Name</th><th>Files</th></tr></thead>\
             <tbody><tr><td class=\"cell-title\">Pump</td><td><a href=\"{folder}/Pump/report.pdf\">report.pdf</a></td></tr></tbody></table></div><br/><br/>"
        );
        let comments = format!("<div><ul class=\"toggle\">{}</ul></div>", comment("Ada Example", "Oct 13, 2026, 11:30 AM", "<div>Is it complete?</div>"));
        page(title, "", &table, &comments)
            .replace("<p class=\"page-description\" dir=\"auto\"></p>", "<p class=\"page-description\" dir=\"auto\">All spare parts</p>")
            .replace("<header>", "<header><img class=\"page-cover-image\" src=\"https://notion.example/cover.jpg\"/>")
    };
    let id = |c: &str| c.repeat(32);
    let data = zip(&[
        (&format!("Parts {}.html", id("a")), database("Parts and tools", "Parts").as_bytes()),
        (&format!("Parts {}.csv", id("a")), b"Name,Files\nPump,Parts/Pump/report.pdf\n"),
        (&format!("Parts/Pump {}.html", id("b")), page("Pump", "", "<p>Notes</p>", "").as_bytes()),
        ("Parts/Pump/report.pdf", b"%PDF-1.4 report"),
        // without pages for its rows, so without a folder
        (
            &format!("Empty {}.html", id("c")),
            page("Empty", "", "<div class=\"collection-content-wrapper\"><table class=\"collection-content\"><tr><th>Name</th></tr></table></div>", "")
                .as_bytes(),
        ),
        (&format!("Empty {}.csv", id("c")), b"Name\nNothing\n"),
    ]);
    let res = upload(&app, &owner, "TWICE", data).await;
    assert_eq!((&res["pages"], &res["attachments"]), (&json!(3), &json!(1)), "{res}");
    let ids = pages(&app, &owner, "TWICE").await;
    let (_, p) = app.get(&owner, &format!("/pages/{}", ids["Parts and tools"])).await;
    let kinds: Vec<&str> = p["content"]["content"].as_array().unwrap().iter().map(|n| n["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["paragraph", "table"], "the description, then the table: {p}");
    assert!(p["content"]["content"][0].to_string().contains("All spare parts"), "{p}");
    assert_eq!(p["cover"], "https://notion.example/cover.jpg");
    assert!(p["content"].to_string().contains(&format!("/pages/{}", ids["Pump"])), "the table of the CSV file: {p}");
    assert_eq!(app.get(&owner, &format!("/pages/{}/comments", ids["Parts and tools"])).await.1.as_array().unwrap().len(), 1);
    let versions: Vec<i32> = sqlx::query_scalar("SELECT v.version FROM attachment_versions v").fetch_all(&app.state.db).await.unwrap();
    assert_eq!(versions, [1]);
}

#[tokio::test(flavor = "multi_thread")]
async fn checkboxes_of_rows_that_the_csv_file_leaves_out() {
    let app = common::spawn().await;
    let owner = app.setup().await;
    app.post(&owner, "/spaces", json!({"key": "CHECK", "name": "Check"})).await;
    let row = |title: &str, on: &str| {
        let properties = format!(
            "<tr class=\"property-row property-row-checkbox\"><th>Paid</th><td><input type=\"checkbox\" class=\"checkbox checkbox-{on}\" disabled=\"\"/></td></tr>"
        );
        page(title, &properties, "<p>Text</p>", "")
    };
    let data = zip(&[
        (&format!("Bills {}.csv", "a".repeat(32)), b"Name,Paid\nWater,Yes\n"),
        (&format!("Bills/Water {}.html", "b".repeat(32)), row("Water", "on").as_bytes()),
        (&format!("Bills/Power {}.html", "c".repeat(32)), row("Power", "on").as_bytes()),
        (&format!("Bills/Gas {}.html", "d".repeat(32)), row("Gas", "off").as_bytes()),
    ]);
    upload(&app, &owner, "CHECK", data).await;
    let ids = pages(&app, &owner, "CHECK").await;
    for (title, value) in [("Water", "Yes"), ("Power", "Yes"), ("Gas", "No")] {
        let (_, p) = app.get(&owner, &format!("/pages/{}/properties", ids[title])).await;
        assert_eq!(p["properties"][0]["value"], value, "{title}: {p}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn dates_of_rows_that_the_csv_file_leaves_out() {
    let app = common::spawn().await;
    let owner = app.setup().await;
    app.post(&owner, "/spaces", json!({"key": "DATES", "name": "Dates"})).await;
    let row = |title: &str, date: &str| {
        let properties = format!("<tr class=\"property-row property-row-date\"><th>Due</th><td><time>@{date}</time></td></tr>");
        page(title, &properties, "<p>Text</p>", "")
    };
    let data = zip(&[
        (&format!("Bills {}.csv", "a".repeat(32)), b"Name,Due\nWater,\"May 13, 2026\"\n"),
        (&format!("Bills/Water {}.html", "b".repeat(32)), row("Water", "May 13, 2026").as_bytes()),
        (&format!("Bills/Power {}.html", "c".repeat(32)), row("Power", "June 2, 2026").as_bytes()),
    ]);
    upload(&app, &owner, "DATES", data).await;
    let ids = pages(&app, &owner, "DATES").await;
    for (title, value) in [("Water", "2026-05-13"), ("Power", "2026-06-02")] {
        let (_, p) = app.get(&owner, &format!("/pages/{}/properties", ids[title])).await;
        assert_eq!((&p["properties"][0]["type"], &p["properties"][0]["value"]), (&json!("date"), &json!(value)), "{title}: {p}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn rows_keep_their_text_and_lead_to_their_database() {
    let app = common::spawn().await;
    let owner = app.setup().await;
    app.post(&owner, "/spaces", json!({"key": "ROWS", "name": "Rows"})).await;
    let database = "a".repeat(32);
    let notes =
        "<tr class=\"property-row property-row-text\"><th>Notes</th><td>See <a href=\"https://example.com/spec\">the spec</a> before ordering</td></tr>";
    let body = format!("<p>Status: waiting for the supplier</p><p>All are in <a href=\"../Parts%20{database}.html\">the list</a></p>");
    let data = zip(&[
        (&format!("Parts {database}.csv"), b"Name,Status,Notes\nPump,Open,\n"),
        (&format!("Parts/Pump {}.html", "b".repeat(32)), page("Pump", "", &body, "").as_bytes()),
        // a row that Notion leaves out of the CSV file
        (&format!("Parts/Valve {}.html", "c".repeat(32)), page("Valve", notes, "<p>Text</p>", "").as_bytes()),
    ]);
    upload(&app, &owner, "ROWS", data).await;
    let ids = pages(&app, &owner, "ROWS").await;
    let s = app.get(&owner, &format!("/pages/{}", ids["Pump"])).await.1["content"].to_string();
    // the lines of the Markdown export look like this, but here it is the page's text
    assert!(s.contains("waiting for the supplier"), "{s}");
    assert!(s.contains(&format!("/pages/{}", ids["Parts"])), "the database has only a CSV file: {s}");
    let (_, p) = app.get(&owner, &format!("/pages/{}/properties", ids["Valve"])).await;
    let notes = p["properties"].as_array().unwrap().iter().find(|q| q["key"] == "Notes").unwrap_or_else(|| panic!("{p}"));
    assert_eq!(notes["value"], "See the spec before ordering", "{p}");
}

#[tokio::test(flavor = "multi_thread")]
async fn comments_need_the_permission_to_comment() {
    let app = common::spawn().await;
    let owner = app.setup().await;
    let (eve, eve_id) = app.user(&owner, "eve@acme.test", "member").await;
    app.post(&owner, "/spaces", json!({"key": "QUIET", "name": "Quiet", "defaultRole": "none"})).await;
    let grants = json!({"grants": [{"subjectType": "user", "subjectId": eve_id, "role": "editor", "denied": ["comment.add"]}]});
    assert_eq!(app.put(&owner, "/spaces/QUIET/permissions", grants).await.0, 204);
    let res = upload(&app, &eve, "QUIET", sample_with_comments()).await;
    assert_eq!((&res["pages"], &res["attachments"]), (&json!(1), &json!(2)), "{res}");
    let id = pages(&app, &eve, "QUIET").await["Launch"].clone();
    assert_eq!(app.get(&eve, &format!("/pages/{id}/comments")).await.1, json!([]));
    // nothing is lost: they are in the page, below its text
    let s = app.get(&eve, &format!("/pages/{id}")).await.1["content"].to_string();
    let mut at = 0;
    for part in [
        "Body text",
        "Ada Example, Oct 13, 2026, 11:30 AM",
        "The plan is ready.",
        "/api/attachments/",
        "Ben Sample, Oct 14, 2026, 9:05 PM",
        "Looks good",
        "Another topic",
    ] {
        at += s[at..].find(part).unwrap_or_else(|| panic!("{part} missing or out of order: {s}"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn comments_keep_their_order_and_text() {
    let app = common::spawn().await;
    let owner = app.setup().await;
    app.post(&owner, "/spaces", json!({"key": "ORDER", "name": "Order"})).await;
    let time = "Oct 13, 2026, 11:30 AM";
    // the time has no seconds: many comments of one minute
    let list: String = (0..30).map(|i| comment("Ada Example", time, &format!("<div>Number {i}</div>"))).collect();
    let html = page("Minute", "", "<p>Text</p>", &format!("<div><ul class=\"toggle\">{list}</ul></div>"));
    // what the export lacks is left open, the text stays
    let odd = [
        "<li><div><span class=\"user\"><b>Ada Example</b></span></div><div>No time</div></li>",
        "<li><div><span class=\"user\"><time>Oct 14, 2026, 11:30 AM</time></span></div><div>No author</div></li>",
        "<li><div>Neither</div></li>",
        "<li><div><span class=\"user\"><b>Ada Example</b> <time>13. Okt. 2026</time></span></div><div>Other date</div></li>",
    ];
    let odd = page("Odd", "", "<p>Text</p>", &odd.map(|c| format!("<div><ul class=\"toggle\">{c}</ul></div>")).concat());
    upload(&app, &owner, "ORDER", zip(&[("Minute.html", html.as_bytes()), ("Odd.html", odd.as_bytes())])).await;
    let ids = pages(&app, &owner, "ORDER").await;
    let (_, c) = app.get(&owner, &format!("/pages/{}/comments", ids["Minute"])).await;
    let texts: Vec<&str> = c.as_array().unwrap().iter().map(|c| c["content"]["content"][0]["content"][0]["text"].as_str().unwrap()).collect();
    assert_eq!(texts, (0..30).map(|i| format!("Number {i}")).collect::<Vec<_>>());
    let times: std::collections::HashSet<&str> = c.as_array().unwrap().iter().map(|c| c["createdAt"].as_str().unwrap()).collect();
    assert_eq!(times.len(), 30, "the order does not depend on the database: {times:?}");
    let (_, c) = app.get(&owner, &format!("/pages/{}/comments", ids["Odd"])).await;
    let c = c.as_array().unwrap();
    let find = |text: &str| c.iter().find(|c| c["content"].to_string().contains(text)).unwrap_or_else(|| panic!("{text}: {c:?}"));
    assert_eq!(c.len(), 4, "{c:?}");
    assert_eq!(find("No time")["authorName"], "Ada Example");
    assert_eq!((&find("No author")["authorName"], &find("No author")["createdAt"]), (&Value::Null, &json!("2026-10-14T11:30:00.000001Z")));
    assert_eq!(find("Neither")["authorName"], Value::Null);
    assert!(find("Other date")["content"].to_string().contains("13. Okt. 2026"));
}

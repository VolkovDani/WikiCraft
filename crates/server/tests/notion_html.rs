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
             <tr class=\"property-row property-row-multi_select\"><th>Tags</th><td><span class=\"selected-value\">pump</span><span class=\"selected-value\">{state} valve</span></td></tr>"
        );
        page("Check", &properties, &format!("<p>It is {state}</p>"), "")
    };
    let states = ["Open", "Done", "Late", "New", "Held"];
    let csv: String = states.iter().rev().map(|s| format!("Check,{s},\"pump, {s} valve\"\n")).collect();
    let mut files = vec![(format!("Parts {}.csv", "a".repeat(32)), format!("Name,State,Tags\n{csv}"))];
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

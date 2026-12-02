pub fn studio_html() -> String {
    let html = include_str!("../assets/studio.html");
    let css = include_str!("../assets/studio.css");
    let js = include_str!("../assets/studio.js");
    html.replace("/*__STUDIO_CSS__*/", css)
        .replace("/*__STUDIO_JS__*/", js)
}

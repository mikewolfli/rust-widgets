use rust_widgets::platform::clipboard::ClipboardContent;
use rust_widgets::platform::ios::IosMobilePlatform;
use rust_widgets::platform::Platform;

#[no_mangle]
pub extern "C" fn clipboard_probe() -> u32 {
    let platform = IosMobilePlatform::new();
    let Some(clipboard) = platform.clipboard_backend() else {
        return 0;
    };
    let mut result = 1;
    if clipboard
        .set_contents(ClipboardContent::Html { html: "<b>hello</b>".into(), plain: "hello".into() })
    {
        result |= 2;
    }
    if clipboard.get_contents_for_type("text/html").as_deref() == Some(b"<b>hello</b>") {
        result |= 4;
    }
    if clipboard.get_contents_for_type("text/plain").as_deref() == Some(b"hello") {
        result |= 8;
    }
    if clipboard.get_contents()
        == Some(ClipboardContent::Html { html: "<b>hello</b>".into(), plain: "hello".into() })
    {
        result |= 16;
    }
    if clipboard.has_format("text/html") && clipboard.has_format("text/plain") {
        result |= 32;
    }
    if platform.capabilities().clipboard {
        result |= 64;
    }
    if !clipboard.set_contents(ClipboardContent::Rtf(b"{\\rtf1 x}".to_vec()))
        && clipboard.get_contents_for_type("text/html").as_deref() == Some(b"<b>hello</b>")
    {
        result |= 128;
    }
    if !clipboard.set_contents(ClipboardContent::Image {
        width: 1,
        height: 1,
        data: vec![1, 2, 3, 4],
    }) && clipboard.get_contents_for_type("text/html").as_deref() == Some(b"<b>hello</b>")
    {
        result |= 256;
    }
    #[cfg(feature = "mobile")]
    if !clipboard.set_contents(ClipboardContent::Files(vec!["/tmp/clipboard-probe".into()]))
        && clipboard.get_contents_for_type("text/html").as_deref() == Some(b"<b>hello</b>")
    {
        result |= 16384;
    }
    let content_type = "application/x-rustwidgets-probe";
    let data = vec![0, 1, 128, 255];
    if clipboard.set_contents(ClipboardContent::Custom {
        content_type: content_type.into(),
        data: data.clone(),
    }) && clipboard.get_contents_for_type(content_type) == Some(data.clone())
    {
        result |= 512;
    }
    if clipboard.get_contents()
        == Some(ClipboardContent::Custom { content_type: content_type.into(), data })
    {
        result |= 1024;
    }
    let unicode = "ni \u{4f60}\u{1f642}";
    if clipboard.set_contents(ClipboardContent::Text(unicode.into()))
        && clipboard.get_contents() == Some(ClipboardContent::Text(unicode.into()))
        && clipboard.get_contents_for_type("text/plain").as_deref() == Some(unicode.as_bytes())
    {
        result |= 2048;
    }
    if clipboard.set_contents(ClipboardContent::Text(String::new()))
        && clipboard.get_contents() == Some(ClipboardContent::Text(String::new()))
        && clipboard.get_contents_for_type("text/plain").as_deref() == Some(&[])
    {
        result |= 4096;
    }
    if clipboard.set_contents_with_type(content_type, &[])
        && clipboard.get_contents_for_type(content_type).as_deref() == Some(&[])
    {
        result |= 8192;
    }
    result
}

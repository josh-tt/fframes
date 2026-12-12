use serde_json::Value;

pub(super) enum Choice {
    Roll,
    Analyze,
    Cancel,
}

struct Row {
    number: u64,
    name: String,
    detail: String,
}

struct Group {
    heading: &'static str,
    rows: Vec<Row>,
}

fn name_without_number(name: &str, number: u64) -> &str {
    let name = name.trim();
    if let Some((prefix, rest)) = name.split_once(char::is_whitespace)
        && prefix.strip_prefix('A').unwrap_or(prefix).parse::<u64>() == Ok(number)
        && !rest.trim().is_empty()
    {
        return rest.trim();
    }
    name
}

fn groups(skipped: &[Value]) -> Vec<Group> {
    let mut ordered: Vec<_> = skipped.iter().collect();
    ordered.sort_by_key(|r| r["track_number"].as_u64());
    let mut groups: Vec<Group> = vec![];
    for row in ordered {
        let number = row["track_number"].as_u64().unwrap_or_default();
        let name = name_without_number(row["name"].as_str().unwrap_or_default(), number);
        let reason = row["reason"].as_str().unwrap_or_default();
        let (heading, detail) = if let Some(file) = reason
            .strip_prefix("No filename matches for ")
            .and_then(|s| s.strip_suffix(" in the Roll source"))
        {
            ("No filename match", file)
        } else if let Some(file) = reason.strip_prefix("Character analysis missing for ") {
            ("Missing Character analysis", file)
        } else if let Some(file) = reason.strip_prefix("Semantic analysis missing for ") {
            ("Missing Semantic analysis", file)
        } else {
            match reason {
                "Track is locked" => ("Locked", ""),
                "No regions to roll" => ("Empty tracks", ""),
                "Assign an approved library pool first" => ("No approved library pool", ""),
                _ => ("Other issues", reason),
            }
        };
        let entry = Row {
            number,
            name: name.into(),
            detail: detail.into(),
        };
        if let Some(group) = groups.iter_mut().find(|g| g.heading == heading) {
            group.rows.push(entry);
        } else {
            groups.push(Group {
                heading,
                rows: vec![entry],
            });
        }
    }
    groups
}

pub(super) fn cleanup(window: &winit::window::Window, report: &Value) -> bool {
    let files = report["files"].as_array().unwrap();
    let size = |bytes: &Value| {
        format!(
            "{:.2} MB",
            bytes.as_u64().unwrap_or_default() as f64 / 1_000_000.
        )
    };
    let title = "Clean Up Project";
    let mut summary = if files.is_empty() {
        "No unused Roll copies are eligible for cleanup.".to_owned()
    } else {
        format!(
            "Remove {} from Project Media? You can undo until you close the project. Files still removed at close go to the Trash.",
            size(&report["bytes"])
        )
    };
    if let Some(n @ 1..) = report["protected_unused"].as_u64() {
        summary.push_str(&format!("\nUnused samples kept for safety  ·  {n}"));
    }
    let base = rfd::MessageDialog::new()
        .set_parent(window)
        .set_title(title);
    if files.is_empty() {
        base.set_description(summary).show();
        return false;
    }
    let action = if files.len() == 1 {
        "Remove 1 Copy".into()
    } else {
        format!("Remove {} Copies", files.len())
    };
    #[cfg(target_os = "macos")]
    {
        let group = Group {
            heading: "Unused Roll copies",
            rows: files
                .iter()
                .map(|f| Row {
                    number: 0,
                    name: f["name"].as_str().unwrap().into(),
                    detail: size(&f["bytes"]),
                })
                .collect(),
        };
        if let Some(choice) = sheet(window, title, &summary, &[group], Some(&action), false) {
            return matches!(choice, Choice::Roll);
        }
    }
    for f in files.iter().take(10) {
        summary.push_str(&format!(
            "\n{}   {}",
            f["name"].as_str().unwrap(),
            size(&f["bytes"])
        ));
    }
    if files.len() > 10 {
        summary.push_str(&format!("\n… and {} more", files.len() - 10));
    }
    use rfd::MessageDialogResult as R;
    let result = base
        .set_description(summary)
        .set_buttons(rfd::MessageButtons::OkCancelCustom(
            action.clone(),
            "Cancel".into(),
        ))
        .show();
    matches!(result, R::Ok | R::Yes) || result == R::Custom(action)
}

pub(super) fn show(
    window: &winit::window::Window,
    count: usize,
    skipped: &[Value],
    sample: Option<&str>,
) -> Choice {
    let groups = groups(skipped);
    let total = count + skipped.len();
    let title = if count == 0 {
        "No tracks can roll".into()
    } else {
        format!("Roll {count} of {total} tracks?")
    };
    let mut summary = match skipped.len() {
        1 => "1 track will stay unchanged.".to_owned(),
        n => format!("{n} tracks will stay unchanged."),
    };
    if let Some(name) = sample {
        summary.push_str(&format!(
            "\nAnalyze Sample will check “{name}” and retry the selection."
        ));
    }
    let action = if count == 1 {
        "Roll 1 Track".into()
    } else {
        format!("Roll {count} Tracks")
    };
    #[cfg(target_os = "macos")]
    if let Some(choice) = sheet(
        window,
        &title,
        &summary,
        &groups,
        (count > 0).then_some(&action),
        sample.is_some(),
    ) {
        return choice;
    }
    use rfd::{MessageButtons as B, MessageDialog, MessageDialogResult as R};
    for group in groups {
        summary.push_str(&format!("\n\n{}", group.heading));
        for row in group.rows {
            summary.push_str(&format!("\nA{:02}   {}", row.number, row.name));
            if !row.detail.is_empty() {
                summary.push_str(&format!("  ·  {}", row.detail));
            }
        }
    }
    let analyze = "Analyze Sample".to_owned();
    let buttons = match (count > 0, sample.is_some()) {
        (true, true) => B::YesNoCancelCustom(action.clone(), analyze.clone(), "Cancel".into()),
        (true, false) => B::OkCancelCustom(action.clone(), "Cancel".into()),
        (false, true) => B::OkCancelCustom(analyze.clone(), "Cancel".into()),
        (false, false) => B::Ok,
    };
    let result = MessageDialog::new()
        .set_parent(window)
        .set_title(title)
        .set_description(summary)
        .set_buttons(buttons)
        .show();
    if count > 0 && (result == R::Custom(action) || result == R::Yes || result == R::Ok) {
        Choice::Roll
    } else if sample.is_some()
        && (result == R::Custom(analyze) || result == R::No || result == R::Ok)
    {
        Choice::Analyze
    } else {
        Choice::Cancel
    }
}

#[cfg(target_os = "macos")]
fn sheet(
    window: &winit::window::Window,
    title: &str,
    summary: &str,
    groups: &[Group],
    action: Option<&str>,
    analyze: bool,
) -> Option<Choice> {
    use objc2_app_kit::{
        NSAlert, NSAlertFirstButtonReturn, NSApplication, NSColor, NSFont, NSImage,
        NSLineBreakMode, NSScrollView, NSTextField, NSView,
    };
    use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};
    let mtm = MainThreadMarker::new()?;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: the borrowed winit handle keeps this AppKit view alive on the main thread.
    let view = unsafe { &*handle.ns_view.cast::<NSView>().as_ptr() };
    let parent = view.window()?;
    let alert = NSAlert::new(mtm);
    let cleanup = title == "Clean Up Project";
    if let Some(icon) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(if cleanup { "trash" } else { "die.face.5" }),
        Some(&NSString::from_str(title)),
    ) {
        // SAFETY: AppKit requires a non-null image.
        unsafe { alert.setIcon(Some(&icon)) };
    }
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(summary));
    const WIDTH: f64 = 456.;
    const ROW: f64 = 25.;
    const HEADER: f64 = 32.;
    let height = groups
        .iter()
        .map(|g| HEADER + ROW * g.rows.len() as f64)
        .sum::<f64>();
    let scroll = NSScrollView::new(mtm);
    scroll.setFrameSize(NSSize::new(WIDTH, height.min(274.)));
    scroll.setDrawsBackground(false);
    scroll.setHasVerticalScroller(height > 274.);
    scroll.setAutohidesScrollers(true);
    let content = NSView::new(mtm);
    content.setFrameSize(NSSize::new(WIDTH - 18., height));
    let regular = NSFont::systemFontOfSize(13.);
    let bold = NSFont::boldSystemFontOfSize(12.);
    let muted = NSColor::secondaryLabelColor();
    let label = |text: &str, x: f64, y: f64, width: f64, header: bool, secondary: bool| {
        let text = NSString::from_str(text);
        let field = NSTextField::labelWithString(&text, mtm);
        field.setFont(Some(if header { &bold } else { &regular }));
        if secondary {
            field.setTextColor(Some(&muted));
        }
        field.setUsesSingleLineMode(true);
        field.setLineBreakMode(if secondary {
            NSLineBreakMode::ByTruncatingMiddle
        } else {
            NSLineBreakMode::ByTruncatingTail
        });
        field.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(width, 19.)));
        field.setToolTip(Some(&text));
        content.addSubview(&field);
    };
    let mut y = height;
    for group in groups {
        y -= HEADER;
        label(group.heading, 0., y + 4., WIDTH - 20., true, false);
        for row in &group.rows {
            y -= ROW;
            if cleanup {
                label(&row.name, 0., y + 2., 332., false, false);
                label(&row.detail, 342., y + 2., 96., false, true);
                continue;
            }
            label(&format!("A{:02}", row.number), 0., y + 2., 46., false, true);
            label(
                &row.name,
                48.,
                y + 2.,
                if row.detail.is_empty() { 390. } else { 176. },
                false,
                false,
            );
            if !row.detail.is_empty() {
                label(&row.detail, 232., y + 2., 206., false, true);
            }
        }
    }
    scroll.setDocumentView(Some(&content));
    content.scrollPoint(NSPoint::new(0., (height - 274.).max(0.)));
    alert.setAccessoryView(Some(&scroll));
    let mut choices = Vec::new();
    if let Some(label) = action {
        let primary = alert.addButtonWithTitle(&NSString::from_str(label));
        if cleanup {
            primary.setKeyEquivalent(&NSString::from_str(""));
        }
        choices.push(Choice::Roll);
    }
    if analyze {
        alert.addButtonWithTitle(&NSString::from_str("Analyze Sample"));
        choices.push(Choice::Analyze);
    }
    alert
        .addButtonWithTitle(&NSString::from_str(if choices.is_empty() {
            "OK"
        } else {
            "Cancel"
        }))
        .setKeyEquivalent(&NSString::from_str("\u{1b}"));
    let done = block2::RcBlock::new(move |code: isize| {
        NSApplication::sharedApplication(mtm).stopModalWithCode(code)
    });
    alert.beginSheetModalForWindow_completionHandler(&parent, Some(&done));
    let index = alert.runModal() - NSAlertFirstButtonReturn;
    Some(
        choices
            .into_iter()
            .nth(index as usize)
            .unwrap_or(Choice::Cancel),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roll_review_groups_matching_reasons_and_orders_tracks() {
        let rows = groups(&[
            serde_json::json!({"track_number":26,"name":"26 Talking Bass","reason":"No filename matches for Bass FX Cluster 1.wav in the Roll source"}),
            serde_json::json!({"track_number":5,"name":"05 Rimshot","reason":"No filename matches for Rim Wonder.wav in the Roll source"}),
            serde_json::json!({"track_number":8,"name":"808 Bass","reason":"Track is locked"}),
        ]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].rows[0].name, "Rimshot");
        assert_eq!(rows[0].rows[1].detail, "Bass FX Cluster 1.wav");
        assert_eq!(rows[1].rows[0].name, "808 Bass");
    }
}

//! AppKit owns selection, focus, paste and IME composition while the player keeps running.
use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertThirdButtonReturn, NSApplication, NSTextField,
};
use objc2_foundation::{MainThreadMarker, NSSize, NSString};
use std::{cell::Cell, rc::Rc};
use winit::window::Window;

pub(super) struct Editor {
    pub track: String,
    pub session: String,
    pub field: Retained<NSTextField>,
    response: Rc<Cell<Option<isize>>>,
    _sheet: Retained<NSAlert>,
}
impl Editor {
    pub fn open(
        window: Rc<Window>,
        track: String,
        session: String,
        value: &str,
        error: Option<&str>,
    ) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let app = NSApplication::sharedApplication(mtm);
        let parent = app.mainWindow().or_else(|| app.keyWindow())?;
        let sheet = NSAlert::new(mtm);
        sheet.setMessageText(&NSString::from_str("Advanced tag filters"));
        let help = "Roll will only use sounds that match every tag. Separate tags with spaces. Leave blank to remove this filter.";
        let message = error.map_or_else(|| help.to_owned(), |e| format!("{e}\n\n{help}"));
        sheet.setInformativeText(&NSString::from_str(&message));
        let field = NSTextField::textFieldWithString(&NSString::from_str(value), mtm);
        field.setFrameSize(NSSize::new(360., 28.));
        field.setPlaceholderString(Some(&NSString::from_str("Example · auto:closed_hat")));
        sheet.setAccessoryView(Some(&field));
        sheet.addButtonWithTitle(&NSString::from_str("Apply"));
        sheet
            .addButtonWithTitle(&NSString::from_str("Cancel"))
            .setKeyEquivalent(&NSString::from_str("\u{1b}"));
        sheet.addButtonWithTitle(&NSString::from_str("Clear"));
        sheet.window().setInitialFirstResponder(Some(&field));
        let response = Rc::new(Cell::new(None));
        let result = response.clone();
        let done = RcBlock::new(move |code: isize| {
            result.set(Some(code));
            window.request_redraw();
        });
        sheet.beginSheetModalForWindow_completionHandler(&parent, Some(&done));
        sheet.window().makeFirstResponder(Some(&field));
        Some(Self {
            track,
            session,
            field,
            response,
            _sheet: sheet,
        })
    }
    pub fn response(&self) -> Option<Option<String>> {
        self.response.get().map(|code| {
            if code == NSAlertFirstButtonReturn {
                Some(self.field.stringValue().to_string())
            } else if code == NSAlertThirdButtonReturn {
                Some(String::new())
            } else {
                None
            }
        })
    }
}

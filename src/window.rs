//! Windows of the daemon itself: an approval with Touch ID in it, a question, and a note
//! that the user is needed somewhere. macOS wants all of this on the main thread, so the
//! work of the daemon runs beside it.

use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender, SyncSender},
    },
    thread,
    time::Duration,
};

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool},
    sel,
};
use objc2_app_kit::*;
use objc2_foundation::{NSEdgeInsets, NSError, NSPoint, NSRect, NSSize, NSString, ns_string};
use objc2_local_authentication::{LAContext, LAPolicy};
use objc2_local_authentication_embedded_ui::LAAuthenticationView;

const WIDTH: f64 = 440.0;
const NOTE_WIDTH: f64 = 340.0;
const MARGIN: f64 = 22.0;
/// With more keys than this, each gets one line, so that the buttons stay on the screen.
const ROOMY: usize = 6;
/// Up to here a command is shown as a whole. A longer one can be scrolled.
const COMMAND_HEIGHT: f64 = 260.0;

static WAKE: OnceLock<SyncSender<()>> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(1);

/// Runs the work in a thread of its own, and keeps this one for windows. AppKit starts
/// only when the first window is needed.
pub fn beside(work: impl FnOnce() + Send + 'static) -> ! {
    let (wake, woken) = mpsc::sync_channel(1);
    let _ = WAKE.set(wake);
    thread::spawn(work);
    unsafe {
        // The signal to stop has to reach the thread that waits for requests.
        let mut signals = std::mem::zeroed();
        libc::sigemptyset(&mut signals);
        libc::sigaddset(&mut signals, libc::SIGTERM);
        libc::pthread_sigmask(libc::SIG_BLOCK, &signals, std::ptr::null_mut());
    }
    let _ = woken.recv();
    let main = MainThreadMarker::new().expect("the first thread");
    let app = NSApplication::sharedApplication(main);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    loop {
        app.run();
    }
}

/// Says whether there is a thread for windows at all, which only the daemon has.
fn on_main(work: impl FnOnce(MainThreadMarker) + Send + 'static) -> bool {
    let Some(wake) = WAKE.get() else {
        return false;
    };
    let _ = wake.try_send(());
    DispatchQueue::main().exec_async(move || {
        work(MainThreadMarker::new().expect("the main queue"));
    });
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Position in `Content::buttons`.
    Button(usize),
    Closed,
    Focus(bool),
    /// The finger or the watch was accepted.
    Touch,
    /// Error code of LocalAuthentication, and the attempt it belongs to.
    NoTouch(isize, u64),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub detail: String,
    /// Such as “Production”, and whether it deserves a warning color.
    pub badge: Option<(String, bool)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Content {
    pub title: String,
    pub text: String,
    pub items: Vec<Item>,
    pub command: Option<String>,
    /// Program and folder, below the command.
    pub place: Vec<String>,
    pub note: String,
    pub buttons: Vec<String>,
    /// The last button stands out.
    pub primary: bool,
    pub touch: bool,
    /// Small, at the edge of the screen, and without taking the keyboard.
    pub corner: bool,
}

/// Closes when it is dropped.
pub struct Window {
    id: u64,
    events: Receiver<Event>,
    attempt: AtomicU64,
}

impl Window {
    pub fn open(content: Content) -> Option<Self> {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let (send, events) = mpsc::channel();
        on_main(move |main| {
            let shown = Shown::new(&content, send, main);
            OPEN.with_borrow_mut(|open| open.insert(id, shown));
        })
        .then_some(Self {
            id,
            events,
            attempt: AtomicU64::new(0),
        })
    }

    pub fn next(&self, wait: Duration) -> Option<Event> {
        self.events.recv_timeout(wait).ok()
    }

    /// Listens to the sensor, from now on in a new attempt. Older ones end.
    pub fn listen(&self) {
        let attempt = self.attempt.fetch_add(1, Ordering::Relaxed) + 1;
        self.with(move |shown, main| shown.listen(attempt, main));
    }

    pub fn is_current(&self, attempt: u64) -> bool {
        self.attempt.load(Ordering::Relaxed) == attempt
    }

    /// No Touch ID any more, only this hint.
    pub fn deaf(&self, hint: &'static str) {
        self.attempt.fetch_add(1, Ordering::Relaxed);
        self.with(move |shown, _| {
            shown.quiet();
            shown.hint.setStringValue(&NSString::from_str(hint));
        });
    }

    /// Asks for the keyboard, without which the sensor may not react.
    pub fn front(&self) {
        self.with(|shown, _| shown.panel.makeKeyAndOrderFront(None));
    }

    fn with(&self, work: impl FnOnce(&mut Shown, MainThreadMarker) + Send + 'static) {
        let id = self.id;
        on_main(move |main| {
            OPEN.with_borrow_mut(|open| {
                if let Some(shown) = open.get_mut(&id) {
                    work(shown, main);
                }
            });
        });
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let id = self.id;
        on_main(move |_| {
            // Out of the list first: closing calls back.
            let shown = OPEN.with_borrow_mut(|open| open.remove(&id));
            if let Some(mut shown) = shown {
                shown.quiet();
                shown.panel.orderOut(None);
            }
        });
    }
}

thread_local! {
    static OPEN: RefCell<HashMap<u64, Shown>> = RefCell::default();
}

/// Whether this Mac can ask for a finger or a watch right now.
pub fn can_touch() -> bool {
    unsafe {
        LAContext::new()
            .canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthenticationWithBiometricsOrCompanion)
            .is_ok()
    }
}

struct Ivars {
    events: Sender<Event>,
    keyboard: bool,
}

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Panel;

    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            self.ivars().keyboard
        }

        #[unsafe(method(becomeKeyWindow))]
        fn become_key(&self) {
            let _: () = unsafe { msg_send![super(self), becomeKeyWindow] };
            let _ = self.ivars().events.send(Event::Focus(true));
        }

        #[unsafe(method(resignKeyWindow))]
        fn resign_key(&self) {
            let _: () = unsafe { msg_send![super(self), resignKeyWindow] };
            let _ = self.ivars().events.send(Event::Focus(false));
        }

        // The Escape key.
        #[unsafe(method(cancelOperation:))]
        fn cancel(&self, _: Option<&AnyObject>) {
            let _ = self.ivars().events.send(Event::Closed);
        }

        #[unsafe(method(press:))]
        fn press(&self, button: &NSButton) {
            let event = usize::try_from(button.tag()).map_or(Event::Closed, Event::Button);
            let _ = self.ivars().events.send(event);
        }
    }
);

struct Shown {
    panel: Retained<Panel>,
    events: Sender<Event>,
    /// Holds the symbol of the sensor.
    slot: Retained<NSStackView>,
    hint: Retained<NSTextField>,
    context: Option<Retained<LAContext>>,
}

impl Shown {
    fn new(content: &Content, events: Sender<Event>, main: MainThreadMarker) -> Self {
        #[cfg(feature = "testing")]
        if std::env::var_os("KEYFERRY_TEST_LIGHT").is_some() {
            let light = NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua });
            NSApplication::sharedApplication(main).setAppearance(light.as_deref());
        }
        let width = if content.corner { NOTE_WIDTH } else { WIDTH };
        let margin = if content.corner { 16.0 } else { MARGIN };
        let inner = width - 2.0 * margin;
        let panel: Retained<Panel> = {
            let this = Panel::alloc(main).set_ivars(Ivars {
                events: events.clone(),
                keyboard: !content.corner,
            });
            let frame = NSRect::new(NSPoint::ZERO, NSSize::new(width, 100.0));
            // Takes the keyboard without bringing an app forward.
            let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
            unsafe {
                msg_send![super(this), initWithContentRect: frame, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false]
            }
        };
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);
        panel.setHidesOnDeactivate(false);
        panel.setMovableByWindowBackground(true);
        panel.setLevel(NSStatusWindowLevel);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary,
        );
        panel.setAnimationBehavior(NSWindowAnimationBehavior::UtilityWindow);
        panel.setTitle(&NSString::from_str(&content.title));

        let body = stack(NSUserInterfaceLayoutOrientation::Vertical, 14.0, main);
        body.setEdgeInsets(NSEdgeInsets {
            top: margin,
            left: margin,
            bottom: margin,
            right: margin,
        });
        body.addArrangedSubview(&head(content, inner, &panel, main));
        if !content.items.is_empty() {
            let compact = content.items.len() > ROOMY;
            let gap = if compact { 5.0 } else { 10.0 };
            let list = stack(NSUserInterfaceLayoutOrientation::Vertical, gap, main);
            for item in &content.items {
                list.addArrangedSubview(&row(item, inner - 28.0, compact, main));
            }
            body.addArrangedSubview(&filled(&list, inner, main));
        }
        if let Some(command) = &content.command {
            let part = stack(NSUserInterfaceLayoutOrientation::Vertical, 6.0, main);
            let (view, scrolls) = code(command, inner - 28.0, main);
            let title = if scrolls {
                "Command (scroll to read all of it)"
            } else {
                "Command"
            };
            part.addArrangedSubview(&text(title, &small(true), &secondary(), inner, main));
            part.addArrangedSubview(&filled(&view, inner, main));
            for place in &content.place {
                part.addArrangedSubview(&text(place, &small(false), &secondary(), inner, main));
            }
            body.addArrangedSubview(&part);
        } else {
            // Without a command, such as the file that is written to.
            for place in &content.place {
                body.addArrangedSubview(&text(place, &small(false), &secondary(), inner, main));
            }
        }
        if !content.note.is_empty() {
            body.addArrangedSubview(&text(&content.note, &normal(), &secondary(), inner, main));
        }

        let foot = stack(NSUserInterfaceLayoutOrientation::Horizontal, 8.0, main);
        let slot = stack(NSUserInterfaceLayoutOrientation::Horizontal, 0.0, main);
        let hint = text("", &normal(), &NSColor::labelColor(), 170.0, main);
        if content.touch {
            hint.setStringValue(ns_string!("Touch ID to allow"));
            foot.addArrangedSubview(&slot);
            foot.addArrangedSubview(&hint);
        }
        let space = NSView::new(main);
        space.setContentHuggingPriority_forOrientation(
            1.0,
            NSLayoutConstraintOrientation::Horizontal,
        );
        foot.addArrangedSubview(&space);
        for (at, title) in content.buttons.iter().enumerate() {
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(title),
                    Some(&panel),
                    Some(sel!(press:)),
                    main,
                )
            };
            button.setTag(at as isize);
            button.setControlSize(NSControlSize::Large);
            if at == 0 && !content.corner {
                // The Escape key.
                button.setKeyEquivalent(ns_string!("\u{1b}"));
            }
            if content.primary && at + 1 == content.buttons.len() {
                foot.addArrangedSubview(&colored(&button, main));
            } else {
                foot.addArrangedSubview(&button);
            }
        }
        if !content.buttons.is_empty() {
            foot.widthAnchor()
                .constraintEqualToConstant(inner)
                .setActive(true);
            if content.touch {
                foot.heightAnchor()
                    .constraintGreaterThanOrEqualToConstant(44.0)
                    .setActive(true);
            }
            body.addArrangedSubview(&foot);
        }

        let glass = NSVisualEffectView::new(main);
        glass.setMaterial(NSVisualEffectMaterial::WindowBackground);
        glass.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        glass.setState(NSVisualEffectState::Active);
        glass.setMaskImage(Some(&rounded(22.0)));
        glass.addSubview(&body);
        body.setTranslatesAutoresizingMaskIntoConstraints(false);
        body.widthAnchor()
            .constraintEqualToConstant(width)
            .setActive(true);
        body.topAnchor()
            .constraintEqualToAnchor(&glass.topAnchor())
            .setActive(true);
        body.leadingAnchor()
            .constraintEqualToAnchor(&glass.leadingAnchor())
            .setActive(true);
        body.layoutSubtreeIfNeeded();
        let size = NSSize::new(width, body.fittingSize().height);
        panel.setContentView(Some(&glass));
        panel.setFrame_display(position(size, content.corner, main), true);
        panel.invalidateShadow();
        #[cfg(feature = "testing")]
        if let Some(file) = std::env::var_os("KEYFERRY_TEST_WINDOW_ID") {
            let _ = std::fs::write(file, panel.windowNumber().to_string());
        }
        if content.corner {
            panel.orderFrontRegardless();
        } else {
            panel.makeKeyAndOrderFront(None);
        }
        Self {
            panel,
            events,
            slot,
            hint,
            context: None,
        }
    }

    fn quiet(&mut self) {
        if let Some(context) = self.context.take() {
            unsafe { context.invalidate() };
        }
        for view in self.slot.arrangedSubviews() {
            view.removeFromSuperview();
        }
    }

    fn listen(&mut self, attempt: u64, main: MainThreadMarker) {
        self.quiet();
        unsafe {
            let context = LAContext::new();
            let view = LAAuthenticationView::initWithContext_controlSize(
                LAAuthenticationView::alloc(main),
                &context,
                NSControlSize::Small,
            );
            self.slot.addArrangedSubview(&view);
            let events = self.events.clone();
            let reply = RcBlock::new(move |success: Bool, error: *mut NSError| {
                let _ = events.send(if success.as_bool() {
                    Event::Touch
                } else {
                    Event::NoTouch(error.as_ref().map_or(0, NSError::code), attempt)
                });
            });
            // The window around it says what this is about.
            context.evaluatePolicy_localizedReason_reply(
                LAPolicy::DeviceOwnerAuthenticationWithBiometricsOrCompanion,
                &self.panel.title(),
                &reply,
            );
            self.context = Some(context);
        }
        self.hint.setStringValue(ns_string!("Touch ID to allow"));
    }
}

fn accent() -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(0.357, 0.239, 0.941, 1.0)
}

fn secondary() -> Retained<NSColor> {
    NSColor::secondaryLabelColor()
}

fn normal() -> Retained<NSFont> {
    NSFont::systemFontOfSize(13.0)
}

fn small(strong: bool) -> Retained<NSFont> {
    NSFont::systemFontOfSize_weight(11.5, unsafe {
        if strong {
            NSFontWeightMedium
        } else {
            NSFontWeightRegular
        }
    })
}

fn stack(
    orientation: NSUserInterfaceLayoutOrientation,
    spacing: f64,
    main: MainThreadMarker,
) -> Retained<NSStackView> {
    let stack = NSStackView::new(main);
    stack.setOrientation(orientation);
    stack.setSpacing(spacing);
    stack.setAlignment(
        if orientation == NSUserInterfaceLayoutOrientation::Vertical {
            NSLayoutAttribute::Leading
        } else {
            NSLayoutAttribute::CenterY
        },
    );
    stack
}

fn text(
    content: &str,
    font: &NSFont,
    color: &NSColor,
    width: f64,
    main: MainThreadMarker,
) -> Retained<NSTextField> {
    let label = NSTextField::wrappingLabelWithString(&NSString::from_str(content), main);
    label.setFont(Some(font));
    label.setTextColor(Some(color));
    label.setSelectable(false);
    label.setPreferredMaxLayoutWidth(width);
    label
        .widthAnchor()
        .constraintLessThanOrEqualToConstant(width)
        .setActive(true);
    label
}

/// The app's icon, the title and what it is about.
fn head(
    content: &Content,
    width: f64,
    panel: &Panel,
    main: MainThreadMarker,
) -> Retained<NSStackView> {
    let size = if content.corner { 32.0 } else { 44.0 };
    let head = stack(NSUserInterfaceLayoutOrientation::Horizontal, 12.0, main);
    head.setAlignment(NSLayoutAttribute::Top);
    let mut rest = width;
    if let Some(icon) = icon() {
        let view = NSImageView::imageViewWithImage(&icon, main);
        view.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        for anchor in [view.widthAnchor(), view.heightAnchor()] {
            anchor.constraintEqualToConstant(size).setActive(true);
        }
        head.addArrangedSubview(&view);
        rest -= size + 12.0;
    }
    if content.corner {
        rest -= 28.0;
    }
    let words = stack(NSUserInterfaceLayoutOrientation::Vertical, 3.0, main);
    let strong =
        NSFont::systemFontOfSize_weight(if content.corner { 13.0 } else { 16.0 }, unsafe {
            NSFontWeightSemibold
        });
    words.addArrangedSubview(&text(
        &content.title,
        &strong,
        &NSColor::labelColor(),
        rest,
        main,
    ));
    if !content.text.is_empty() {
        words.addArrangedSubview(&text(&content.text, &normal(), &secondary(), rest, main));
    }
    words
        .widthAnchor()
        .constraintEqualToConstant(rest)
        .setActive(true);
    head.addArrangedSubview(&words);
    if content.corner
        && let Some(cross) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            ns_string!("xmark"),
            Some(ns_string!("Close")),
        )
    {
        let close = unsafe {
            NSButton::buttonWithImage_target_action(&cross, Some(panel), Some(sel!(press:)), main)
        };
        close.setBordered(false);
        close.setTag(-1);
        close.setContentTintColor(Some(&secondary()));
        for anchor in [close.widthAnchor(), close.heightAnchor()] {
            anchor.constraintEqualToConstant(16.0).setActive(true);
        }
        head.addArrangedSubview(&close);
    }
    head
}

fn icon() -> Option<Retained<NSImage>> {
    let workspace = NSWorkspace::sharedWorkspace();
    let app = workspace.URLForApplicationWithBundleIdentifier(ns_string!("dev.keyferry.app"))?;
    Some(workspace.iconForFile(&*app.path()?))
}

fn row(item: &Item, width: f64, compact: bool, main: MainThreadMarker) -> Retained<NSStackView> {
    let words = stack(NSUserInterfaceLayoutOrientation::Vertical, 2.0, main);
    let top = stack(NSUserInterfaceLayoutOrientation::Horizontal, 8.0, main);
    let strong = NSFont::systemFontOfSize_weight(13.0, unsafe { NSFontWeightMedium });
    let badge = item.badge.as_ref().map(|(title, warning)| {
        let color = if *warning {
            warning_color(main)
        } else {
            secondary()
        };
        text(title, &small(true), &color, 90.0, main)
    });
    let rest = width - if badge.is_some() { 98.0 } else { 0.0 };
    let beside = compact && !item.detail.is_empty();
    let name_width = if beside { rest / 2.0 } else { rest };
    top.addArrangedSubview(&text(
        &item.name,
        &strong,
        &NSColor::labelColor(),
        name_width,
        main,
    ));
    if beside {
        top.addArrangedSubview(&text(
            // In one line the name of the variable says enough.
            item.detail.strip_prefix("As ").unwrap_or(&item.detail),
            &small(false),
            &secondary(),
            rest - name_width - 8.0,
            main,
        ));
    }
    if let Some(badge) = badge {
        top.addArrangedSubview(&badge);
    }
    words.addArrangedSubview(&top);
    if !item.detail.is_empty() && !compact {
        words.addArrangedSubview(&text(
            &item.detail,
            &small(false),
            &secondary(),
            width,
            main,
        ));
    }
    words
}

/// The orange of macOS is hard to read on white.
fn warning_color(main: MainThreadMarker) -> Retained<NSColor> {
    let look = NSApplication::sharedApplication(main).effectiveAppearance();
    let orange = NSColor::systemOrangeColor();
    if look.name().to_string().contains("Dark") {
        return orange;
    }
    orange
        .blendedColorWithFraction_ofColor(0.35, &NSColor::blackColor())
        .unwrap_or(orange)
}

/// The command as it is, and whether it has to be scrolled.
fn code(command: &str, width: f64, main: MainThreadMarker) -> (Retained<NSView>, bool) {
    let font = NSFont::monospacedSystemFontOfSize_weight(12.0, unsafe { NSFontWeightRegular });
    let label = text(command, &font, &NSColor::labelColor(), width, main);
    label.setSelectable(true);
    label.setLineBreakMode(NSLineBreakMode::ByCharWrapping);
    let height = label.fittingSize().height;
    if height <= COMMAND_HEIGHT {
        return (label.into_super().into_super(), false);
    }
    let scroll = NSTextView::scrollableTextView(main);
    scroll.setDrawsBackground(false);
    scroll.setAutohidesScrollers(false);
    scroll.setScrollerStyle(NSScrollerStyle::Legacy);
    if let Some(view) = scroll
        .documentView()
        .and_then(|view| view.downcast::<NSTextView>().ok())
    {
        view.setString(&NSString::from_str(command));
        view.setFont(Some(&font));
        view.setTextColor(Some(&NSColor::labelColor()));
        view.setEditable(false);
        view.setDrawsBackground(false);
    }
    scroll
        .widthAnchor()
        .constraintEqualToConstant(width)
        .setActive(true);
    scroll
        .heightAnchor()
        .constraintEqualToConstant(COMMAND_HEIGHT)
        .setActive(true);
    (scroll.into_super(), true)
}

/// A soft area around something.
fn filled(inside: &NSView, width: f64, main: MainThreadMarker) -> Retained<NSBox> {
    let area = plain_box(12.0, &NSColor::quaternarySystemFillColor(), main);
    if let Some(holder) = area.contentView() {
        holder.addSubview(inside);
    }
    inside.setTranslatesAutoresizingMaskIntoConstraints(false);
    area.widthAnchor()
        .constraintEqualToConstant(width)
        .setActive(true);
    for (one, two, gap) in [
        (inside.topAnchor(), area.topAnchor(), 11.0),
        (area.bottomAnchor(), inside.bottomAnchor(), 11.0),
    ] {
        one.constraintEqualToAnchor_constant(&two, gap)
            .setActive(true);
    }
    inside
        .leadingAnchor()
        .constraintEqualToAnchor_constant(&area.leadingAnchor(), 14.0)
        .setActive(true);
    area
}

/// A button in our color. The one of macOS turns gray in a window without the keyboard.
fn colored(button: &NSButton, main: MainThreadMarker) -> Retained<NSBox> {
    let area = plain_box(14.0, &accent(), main);
    button.setBordered(false);
    button.setContentTintColor(Some(&NSColor::whiteColor()));
    let width = button.fittingSize().width + 28.0;
    if let Some(holder) = area.contentView() {
        holder.addSubview(button);
    }
    button.setTranslatesAutoresizingMaskIntoConstraints(false);
    for (one, two) in [
        (button.topAnchor(), area.topAnchor()),
        (button.bottomAnchor(), area.bottomAnchor()),
    ] {
        one.constraintEqualToAnchor(&two).setActive(true);
    }
    button
        .leadingAnchor()
        .constraintEqualToAnchor(&area.leadingAnchor())
        .setActive(true);
    button
        .widthAnchor()
        .constraintEqualToAnchor(&area.widthAnchor())
        .setActive(true);
    area.widthAnchor()
        .constraintEqualToConstant(width)
        .setActive(true);
    area.heightAnchor()
        .constraintEqualToConstant(28.0)
        .setActive(true);
    area
}

fn plain_box(radius: f64, color: &NSColor, main: MainThreadMarker) -> Retained<NSBox> {
    let area = NSBox::new(main);
    area.setBoxType(NSBoxType::Custom);
    area.setTitlePosition(NSTitlePosition::NoTitle);
    area.setBorderWidth(0.0);
    area.setCornerRadius(radius);
    area.setFillColor(color);
    area.setContentViewMargins(NSSize::ZERO);
    area.setContentView(Some(&NSView::new(main)));
    area
}

/// Cuts the corners off, and its middle stretches.
fn rounded(radius: f64) -> Retained<NSImage> {
    let edge = radius * 2.0 + 1.0;
    let draw = RcBlock::new(move |rect: NSRect| {
        NSColor::blackColor().set();
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius).fill();
        Bool::YES
    });
    let image =
        NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(edge, edge), false, &draw);
    image.setCapInsets(NSEdgeInsets {
        top: radius,
        left: radius,
        bottom: radius,
        right: radius,
    });
    image
}

/// On the screen where the user is working.
fn position(size: NSSize, corner: bool, main: MainThreadMarker) -> NSRect {
    let mouse = NSEvent::mouseLocation();
    let within = |frame: NSRect| {
        (frame.origin.x..frame.origin.x + frame.size.width).contains(&mouse.x)
            && (frame.origin.y..=frame.origin.y + frame.size.height).contains(&mouse.y)
    };
    let area = NSScreen::screens(main)
        .iter()
        .find(|screen| within(screen.frame()))
        .or_else(|| NSScreen::mainScreen(main))
        .map_or(
            NSRect::new(NSPoint::ZERO, NSSize::new(1200.0, 800.0)),
            |screen| screen.visibleFrame(),
        );
    let free = NSSize::new(area.size.width - size.width, area.size.height - size.height);
    let (x, y) = if corner {
        (free.width - 14.0, free.height - 14.0)
    } else {
        (free.width / 2.0, free.height * 0.62)
    };
    NSRect::new(
        NSPoint::new(area.origin.x + x, area.origin.y + y.max(0.0)),
        size,
    )
}

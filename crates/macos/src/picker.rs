//! The panels for the date, time and color fields of a page (ADR 0195): a calendar and a
//! clock in a popover at the field, and the color panel of macOS.
//!
//! A panel stays open while the application goes on: what the user does in it comes to a
//! callback on the main thread, during the event that `AppKit` handles.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSButton, NSColor, NSColorPanel, NSColorSpace, NSDatePicker,
    NSDatePickerElementFlags, NSDatePickerStyle, NSEventType, NSPopover, NSPopoverBehavior,
    NSPopoverDelegate, NSView, NSViewController, NSWindowWillCloseNotification,
};
use objc2_foundation::{
    NSCalendar, NSCalendarIdentifierGregorian, NSDate, NSDateFormatter, NSDateFormatterStyle,
    NSNotification, NSNotificationCenter, NSPoint, NSRect, NSRectEdge, NSSize, NSString,
    NSTimeZone,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The space around the calendar and the height of the row with the buttons, in points.
const SPACE: f64 = 12.0;
const BUTTONS: f64 = 32.0;

/// The part of the height of the calendar over the days: the month with the arrows to
/// other months, and the days of the week (measured on macOS 26).
const HEAD: f64 = 0.21;

/// What a panel shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Panel {
    /// A color: red, green and blue in sRGB.
    Color([u8; 3]),
    /// A calendar, a clock or both.
    Date(DatePanel),
}

/// A calendar, a clock or both. The times are in ms since 1970 in UTC: the panel shows
/// them without a time zone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DatePanel {
    /// The calendar.
    pub day: bool,
    /// The clock.
    pub time: bool,
    /// What is selected; the present if there is nothing.
    pub value: Option<f64>,
    /// The first time that the user can pick.
    pub min: Option<f64>,
    /// The last time that the user can pick.
    pub max: Option<f64>,
}

/// What the user did in a panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    /// They picked a color; the panel stays open.
    Color([u8; 3]),
    /// They picked a time.
    Time(f64),
    /// They want the field empty.
    Nothing,
    /// The panel closed.
    Closed,
}

struct State {
    said: Box<dyn Fn(u32, Pick)>,
    /// The number of the panel that is open, from [`Picker::show`].
    id: Cell<u32>,
    /// The popover that is open.
    popover: RefCell<Option<Retained<NSPopover>>>,
    /// It has a calendar, and a clock. Without a clock one click is enough.
    day: Cell<bool>,
    time: Cell<bool>,
    /// The color panel is open for a field.
    color: Cell<bool>,
}

define_class!(
    // SAFETY: `NSObject` has no rules for subclasses, and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = State]
    struct Target;

    // SAFETY: the protocol has no rules.
    unsafe impl NSObjectProtocol for Target {}

    // SAFETY: the method has the arguments of the protocol.
    unsafe impl NSPopoverDelegate for Target {
        #[unsafe(method(popoverDidClose:))]
        fn popover_did_close(&self, notification: &NSNotification) {
            // One that made room for another is not the open one any more.
            let closed = notification.object();
            let same = |open: &Retained<NSPopover>| {
                closed.as_deref().is_some_and(|closed| {
                    let open: &AnyObject = open;
                    std::ptr::eq(closed, open)
                })
            };
            if self.ivars().popover.borrow().as_ref().is_some_and(same) {
                self.ivars().popover.take();
                self.say(Pick::Closed);
            }
        }
    }

    impl Target {
        #[unsafe(method(swbPickDate:))]
        fn pick_date(&self, picker: &NSDatePicker) {
            // A click calls this wherever it is.
            let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
            let click = event.filter(|event| {
                let kind = event.r#type();
                kind == NSEventType::LeftMouseDown || kind == NSEventType::LeftMouseUp
            });
            if let Some(click) = &click {
                let at = picker.convertPoint_fromView(click.locationInWindow(), None);
                let height = picker.frame().size.height;
                let below = if picker.isFlipped() {
                    at.y
                } else {
                    height - at.y
                };
                if self.ivars().day.get() && below < height * HEAD {
                    return;
                }
            }
            self.say(Pick::Time(ms(&picker.dateValue())));
            if click.is_some() && self.ivars().day.get() && !self.ivars().time.get() {
                self.close_popover();
            }
        }

        #[unsafe(method(swbPickNow:))]
        fn pick_now(&self, _sender: &AnyObject) {
            self.say(Pick::Time(now()));
            self.close_popover();
        }

        #[unsafe(method(swbPickNothing:))]
        fn pick_nothing(&self, _sender: &AnyObject) {
            self.say(Pick::Nothing);
            self.close_popover();
        }

        #[unsafe(method(swbPickColor:))]
        fn pick_color(&self, panel: &NSColorPanel) {
            // The panel calls this later than the change, also when it is closed.
            let color = panel.color().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace());
            if let Some(color) = color.filter(|_| self.ivars().color.get()) {
                let byte = |part: f64| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
                self.say(Pick::Color([
                    byte(color.redComponent()),
                    byte(color.greenComponent()),
                    byte(color.blueComponent()),
                ]));
            }
        }

        #[unsafe(method(swbColorPanelClosed:))]
        fn color_panel_closed(&self, _notification: &NSNotification) {
            if self.ivars().color.replace(false) {
                self.leave_color_panel();
                self.say(Pick::Closed);
            }
        }
    }
);

impl Target {
    fn new(said: impl Fn(u32, Pick) + 'static, main_thread: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main_thread).set_ivars(State {
            said: Box::new(said),
            id: Cell::new(0),
            popover: RefCell::new(None),
            day: Cell::new(false),
            time: Cell::new(false),
            color: Cell::new(false),
        });
        // SAFETY: the designated initializer of `NSObject`.
        unsafe { msg_send![super(this), init] }
    }

    fn say(&self, pick: Pick) {
        (self.ivars().said)(self.ivars().id.get(), pick);
    }

    /// The color panel, which the application has once, says nothing here any more.
    fn leave_color_panel(&self) {
        let target: &AnyObject = self;
        // SAFETY: the observer is the one of `show_color`.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver(target) };
        let panel = NSColorPanel::sharedColorPanel(self.mtm());
        // SAFETY: no target is always right.
        unsafe { panel.setTarget(None) };
    }

    /// Closes the popover; [`Pick::Closed`] follows.
    fn close_popover(&self) {
        let popover = self.ivars().popover.borrow().clone();
        if let Some(popover) = popover {
            popover.close();
        }
    }
}

/// The time of a date in ms since 1970.
fn ms(date: &NSDate) -> f64 {
    (date.timeIntervalSince1970() * 1000.0).round()
}

fn date(ms: f64) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(ms / 1000.0)
}

/// The date and the time of the user's clocks, as if they were in UTC.
fn now() -> f64 {
    let now = NSDate::now();
    let offset = NSTimeZone::localTimeZone().secondsFromGMTForDate(&now);
    ms(&now) + offset as f64 * 1000.0
}

/// The patterns of Unicode with which the user's system writes a short date and a time of
/// day (<https://www.unicode.org/reports/tr35/tr35-dates.html#Date_Format_Patterns>).
pub fn date_patterns() -> (String, String) {
    let pattern = |date, time| {
        let formatter = NSDateFormatter::new();
        formatter.setDateStyle(date);
        formatter.setTimeStyle(time);
        formatter.dateFormat().to_string()
    };
    let (none, short) = (
        NSDateFormatterStyle::NoStyle,
        NSDateFormatterStyle::ShortStyle,
    );
    (pattern(short, none), pattern(none, short))
}

/// The panels. One is open at a time.
pub struct Picker {
    target: Retained<Target>,
    main_thread: MainThreadMarker,
}

impl std::fmt::Debug for Picker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picker").finish_non_exhaustive()
    }
}

impl Picker {
    /// `said` gets the number of the panel and what the user does in it. `None` on another
    /// thread than the main thread.
    pub fn new(said: impl Fn(u32, Pick) + 'static) -> Option<Picker> {
        let main_thread = MainThreadMarker::new()?;
        Some(Picker {
            target: Target::new(said, main_thread),
            main_thread,
        })
    }

    /// Shows `panel` with the number `id` for the field at `rect` (x, y, width, height), in
    /// points from the top left of the window's content, instead of the one that is open.
    /// False if it cannot.
    pub fn show(
        &self,
        window: &impl HasWindowHandle,
        [x, y, width, height]: [f64; 4],
        (id, panel): (u32, &Panel),
    ) -> bool {
        self.close();
        self.target.ivars().id.set(id);
        let date = match panel {
            Panel::Color(color) => {
                self.show_color(*color);
                return true;
            }
            Panel::Date(date) => date,
        };
        let Some(view) = window.window_handle().ok().and_then(|handle| {
            let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
                return None;
            };
            let view: NonNull<NSView> = handle.ns_view.cast();
            // SAFETY: an `AppKit` window handle holds a valid `NSView`; this is the main
            // thread.
            unsafe { Retained::retain(view.as_ptr()) }
        }) else {
            return false;
        };
        // A popover outside its view raises an exception or does nothing.
        let size = view.frame().size;
        let (left, top) = (x.clamp(0.0, size.width), y.clamp(0.0, size.height));
        let right = (x + width).clamp(left, size.width);
        let bottom = (y + height).clamp(top, size.height);
        if right - left < 1.0 || bottom - top < 1.0 {
            return false;
        }
        let (place, below) = if view.isFlipped() {
            (top, NSRectEdge::MaxY)
        } else {
            (size.height - bottom, NSRectEdge::MinY)
        };
        let at = NSRect::new(
            NSPoint::new(left, place),
            NSSize::new(right - left, bottom - top),
        );
        let (content, picker) = self.date_view(date);
        let controller = NSViewController::new(self.main_thread);
        controller.setView(&content);
        let popover = NSPopover::new(self.main_thread);
        popover.setContentViewController(Some(&controller));
        popover.setContentSize(content.frame().size);
        popover.setBehavior(NSPopoverBehavior::Transient);
        popover.setDelegate(Some(ProtocolObject::from_ref(&*self.target)));
        let state = self.target.ivars();
        state.day.set(date.day);
        state.time.set(date.time);
        state.popover.replace(Some(popover.clone()));
        popover.showRelativeToRect_ofView_preferredEdge(at, &view, below);
        if !popover.isShown() {
            state.popover.take();
            return false;
        }
        // The keys go to the calendar.
        if let Some(window) = content.window() {
            window.makeFirstResponder(Some(&picker));
        }
        true
    }

    /// The calendar and the clock with the buttons below.
    fn date_view(&self, panel: &DatePanel) -> (Retained<NSView>, Retained<NSDatePicker>) {
        let picker = NSDatePicker::new(self.main_thread);
        picker.setDatePickerStyle(NSDatePickerStyle::ClockAndCalendar);
        let mut elements = NSDatePickerElementFlags::empty();
        if panel.day {
            elements |= NSDatePickerElementFlags::YearMonthDay;
        }
        if panel.time {
            elements |= NSDatePickerElementFlags::HourMinute;
        }
        picker.setDatePickerElements(elements);
        picker.setBordered(false);
        picker.setDrawsBackground(false);
        // SAFETY: the constant of Foundation is always there.
        let gregorian = unsafe { NSCalendarIdentifierGregorian };
        picker.setCalendar(NSCalendar::calendarWithIdentifier(gregorian).as_deref());
        picker.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));
        picker.setMinDate(panel.min.map(date).as_deref());
        picker.setMaxDate(panel.max.map(date).as_deref());
        picker.setDateValue(&date(panel.value.unwrap_or_else(now)));
        let target: &AnyObject = &self.target;
        // SAFETY: the target has the action's method. The control keeps a weak reference to
        // it; the target lives longer than the popover, which `drop` closes.
        unsafe { picker.setTarget(Some(target)) };
        // SAFETY: the selector is of a method with one argument, the sender.
        unsafe { picker.setAction(Some(sel!(swbPickDate:))) };
        picker.sizeToFit();
        let size = picker.frame().size;
        picker.setFrameOrigin(NSPoint::new(SPACE, SPACE + BUTTONS));
        let (width, height) = (
            size.width + 2.0 * SPACE,
            size.height + 2.0 * SPACE + BUTTONS,
        );
        let content = NSView::initWithFrame(
            NSView::alloc(self.main_thread),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
        );
        content.addSubview(&picker);
        let button = |title: &str, action| {
            // SAFETY: as above.
            unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(title),
                    Some(target),
                    Some(action),
                    self.main_thread,
                )
            }
        };
        let clear = button("Clear", sel!(swbPickNothing:));
        clear.setFrameOrigin(NSPoint::new(SPACE - 4.0, SPACE - 4.0));
        content.addSubview(&clear);
        let now = button(if panel.day { "Today" } else { "Now" }, sel!(swbPickNow:));
        let left = width - now.frame().size.width - SPACE + 4.0;
        now.setFrameOrigin(NSPoint::new(left, SPACE - 4.0));
        content.addSubview(&now);
        (content, picker)
    }

    fn show_color(&self, [red, green, blue]: [u8; 3]) {
        let panel = NSColorPanel::sharedColorPanel(self.main_thread);
        let part = |byte: u8| f64::from(byte) / 255.0;
        // A new color calls the action: the target comes after it.
        panel.setColor(&NSColor::colorWithSRGBRed_green_blue_alpha(
            part(red),
            part(green),
            part(blue),
            1.0,
        ));
        panel.setShowsAlpha(false);
        panel.setContinuous(true);
        let target: &AnyObject = &self.target;
        // SAFETY: the target has the action's method. The panel keeps a weak reference to
        // it, which `leave_color_panel` takes away before the target goes.
        unsafe { panel.setTarget(Some(target)) };
        // SAFETY: the selector is of a method with one argument, the sender.
        unsafe { panel.setAction(Some(sel!(swbPickColor:))) };
        // SAFETY: the target has the method, for a notification; `leave_color_panel`
        // removes it.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                target,
                sel!(swbColorPanelClosed:),
                Some(NSWindowWillCloseNotification),
                Some(&panel),
            );
        }
        self.target.ivars().color.set(true);
        panel.makeKeyAndOrderFront(None);
    }

    /// Closes the panel that is open, without [`Pick::Closed`].
    pub fn close(&self) {
        let state = self.target.ivars();
        let popover = state.popover.take();
        if let Some(popover) = popover {
            popover.close();
        }
        if state.color.replace(false) {
            self.target.leave_color_panel();
            NSColorPanel::sharedColorPanel(self.main_thread).close();
        }
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        self.close();
    }
}

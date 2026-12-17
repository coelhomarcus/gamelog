//! A date, typed as dd/mm/aaaa or picked from a calendar. Typing stays: a date years back is a
//! few keys away, and a few dozen clicks through the months.

use crate::widgets::Button;
use chrono::{Datelike, Local, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Sizable as _,
    button::ButtonVariants as _,
    calendar::{Calendar, CalendarEvent, CalendarState, Date},
    input::{Input, InputState},
    popover::Popover,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use jiff::civil;

use crate::{format, widgets::Glassy as _};

pub struct DateField {
    input: Entity<InputState>,
    calendar: Entity<CalendarState>,
    is_open: bool,
    _picked: Subscription,
}

impl DateField {
    pub fn new(date: Option<NaiveDate>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .mask_pattern("99/99/9999")
                .placeholder("dd/mm/aaaa")
                .default_value(date.map(format::date).unwrap_or_default())
        });
        let calendar = cx.new(|cx| CalendarState::new(window, cx));
        let picked = cx.subscribe_in(&calendar, window, |this, _, event, window, cx| {
            let CalendarEvent::Selected(date) = event;
            if let Some(date) = date.start().and_then(from_civil) {
                this.pick(date, window, cx);
            }
        });
        Self {
            input,
            calendar,
            is_open: false,
            _picked: picked,
        }
    }

    /// What is typed, which may not be a date yet.
    pub fn text(&self, cx: &App) -> SharedString {
        self.input.read(cx).value()
    }

    /// The date, `None` when the field is empty. Fails when the text is no date.
    pub fn date(&self, cx: &App) -> Result<Option<NaiveDate>, ()> {
        format::parse_date(&self.text(cx))
    }

    pub fn set(&mut self, date: NaiveDate, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_value(format::date(date), window, cx)
        });
    }

    /// Takes the date picked in the calendar, which closes.
    fn pick(&mut self, date: NaiveDate, window: &mut Window, cx: &mut Context<Self>) {
        self.set(date, window, cx);
        self.is_open = false;
        cx.notify();
    }

    fn toggle(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.is_open = open;
        if open {
            // The calendar opens on the date typed, if there is one.
            let date = self.date(cx).ok().flatten().and_then(to_civil);
            self.calendar.update(cx, |calendar, cx| {
                calendar.set_date(Date::Single(date), window, cx);
            });
        }
        cx.notify();
    }
}

impl Render for DateField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let calendar = self.calendar.clone();
        let this = cx.entity().downgrade();
        let field = this.clone();
        let picker = Popover::new("calendar")
            .anchor(Anchor::TopRight)
            .open(self.is_open)
            .on_open_change(move |open, window, cx| {
                this.update(cx, |this, cx| this.toggle(*open, window, cx))
                    .ok();
            })
            .trigger(
                Button::new("open-calendar")
                    .ghost()
                    .small()
                    .icon(IconName::Calendar)
                    .tooltip("Escolher no calendário"),
            )
            .content(move |_, _, _| {
                let field = field.clone();
                v_flex()
                    .gap_2()
                    // The popover is its frame already.
                    .child(Calendar::new(&calendar).border_0().p_0())
                    .child(
                        Button::new("today")
                            .glassy()
                            .w_full()
                            .label("Hoje")
                            .on_click(move |_, window, cx| {
                                let today = Local::now().date_naive();
                                field
                                    .update(cx, |this, cx| this.pick(today, window, cx))
                                    .ok();
                            }),
                    )
            });
        // The room around the icon in its button goes into the padding of the field, so that the
        // icon itself ends where the text of the field starts.
        Input::new(&self.input).suffix(div().mr(px(-4.)).child(picker))
    }
}

fn to_civil(date: NaiveDate) -> Option<civil::Date> {
    let (year, month, day) = (date.year(), date.month(), date.day());
    civil::Date::new(
        i16::try_from(year).ok()?,
        i8::try_from(month).ok()?,
        i8::try_from(day).ok()?,
    )
    .ok()
}

fn from_civil(date: civil::Date) -> Option<NaiveDate> {
    let (month, day) = (
        u32::try_from(date.month()).ok()?,
        u32::try_from(date.day()).ok()?,
    );
    NaiveDate::from_ymd_opt(date.year().into(), month, day)
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::{from_civil, to_civil};

    #[test]
    fn converts_dates_both_ways() {
        let date = NaiveDate::from_ymd_opt(2015, 2, 28).unwrap();
        let civil = to_civil(date).unwrap();
        assert_eq!((civil.year(), civil.month(), civil.day()), (2015, 2, 28));
        assert_eq!(from_civil(civil), Some(date));
    }
}

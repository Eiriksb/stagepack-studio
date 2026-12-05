//! Working out the form: the thing selected, its component's arguments, the fields made from
//! them, and keeping them showing what the talk says.

use super::*;

/// A kept component in a line: what it is, its tag, where typing goes back to, and its pick.
type KeptInline = (Selected, slides_format::Tag, Option<(usize, Selection)>, u64);

impl Inspector {
    /// What the panel shows for what's selected on the slide shown, if anything is, or else the
    /// table the caret is in a cell of: the form's shape, what it's for, and what that has.
    pub(super) fn subject(&mut self, cx: &mut Context<Self>) -> Option<(Shape, Subject, Values)> {
        let document = self.document.clone()?;
        // A component in a line of the text being typed, before anything selected.
        let inline = {
            let document = document.read(cx);
            document.text().filter(|editing| editing.slide == document.current()).and_then(|editing| {
                let source = document.inline_element_at_caret()?;
                let tag = find_tag(document.talk(), editing.slide, &source)?.clone();
                let resume = document.text_flow().map(|flow| (flow, editing.edit.selection));
                Some((Selected { slide: editing.slide, source }, tag, resume, document.selection_pick()))
            })
        };
        let inline = inline.or_else(|| self.kept_inline(&document, cx));
        if let Some((thing, tag, resume, pick)) = inline {
            let heading = selection::spaced(&tag.name);
            let (shape, values) = self.tag_shape(&document, pick, heading, tag, cx);
            return Some((shape, Subject::Inline { thing, resume }, values));
        }
        if let Some(subject) = self.several_or_area(&document, cx) {
            return Some(subject);
        }
        let (selected, pick, block, heading) = {
            let document = document.read(cx);
            let in_cell = || {
                let here = document.table_here().filter(|here| here.caret)?;
                Some(Selected { slide: here.slide, source: here.table })
            };
            let selected = document.selected().cloned().or_else(in_cell).filter(|selected| selected.slide == document.current())?;
            let talk = document.talk();
            let block = selection::block_at(&talk.slides.get(selected.slide)?.blocks, &selected.source)?.clone();
            let heading = selection::name_of(talk, selected.slide, &selected.source)?;
            (selected, document.selection_pick(), block, heading)
        };
        let mut shape = Shape { pick, tag: None, heading, message: None, specs: Vec::new(), library: LibraryActions::default() };
        let tag = match block {
            Block::Picture { src, .. } => {
                shape.message = Some(file_name(&src).to_string());
                None
            }
            Block::Table { rows, .. } => {
                shape.message = Some(table_size(&rows));
                None
            }
            Block::Tag(tag) => {
                let (tagged, _) = self.tag_shape(&document, pick, shape.heading.clone(), tag.clone(), cx);
                shape = tagged;
                Some(tag)
            }
            _ => return None,
        };
        let values = tag.map_or_else(Values::default, |tag| {
            Values(shape.specs.iter().filter_map(|spec| Some((spec.attr.clone(), tag.attr(&spec.attr)?.to_string()))).collect())
        });
        Some((shape, Subject::Thing(selected), values))
    }

    /// The form's shape for `tag`, a tag picked `pick` called `heading`, and what it has as each
    /// of its fields' attributes.
    fn tag_shape(&mut self, document: &Entity<Document>, pick: u64, heading: String, tag: slides_format::Tag, cx: &mut Context<Self>) -> (Shape, Values) {
        let mut shape = Shape { pick, tag: None, heading, message: None, specs: Vec::new(), library: LibraryActions::default() };
        // Text boxes are the format's own, with no component.
        if tag.name != "Text" {
            match self.schema(document, pick, &tag.name, cx) {
                Some(schema) => {
                    let ordered = labels::ordered(&tag.name, &schema.props);
                    shape.specs.extend(ordered.iter().map(|(prop, label)| Spec::of(&tag.name, prop, label.clone())));
                }
                None => {
                    let own = document.read(cx).components().iter().any(|info| info.tag == tag.name);
                    shape.message = Some(if own { NEEDS_BUILD } else { NO_SUCH_COMPONENT }.to_string());
                }
            }
        }
        if shape.message.is_none() && is_positioned(&tag) {
            shape.specs.extend(Spec::place());
            // A model is turned by hand and turns on its own, so how its box is turned on
            // the slide is called something else.
            if tag.name == "Model"
                && let Some(spec) = shape.specs.iter_mut().find(|spec| spec.place && spec.attr == "rotate")
            {
                spec.label = ROTATION.to_string();
            }
        }
        if tag.name == "Video" && shape.message.is_none() {
            let pictures = self.talk_pictures(document, pick, cx);
            video_form(&mut shape, &tag, pictures);
        }
        // What a button's `run` and `step` do happens only in the show.
        if tag.name == "Button" {
            for spec in shape.specs.iter_mut().filter(|spec| spec.attr == "run" || spec.attr == "step") {
                spec.note = Some(RUNS_IN_SHOW.to_string());
            }
        }
        if (tag.name == "Model" || tag.name == "Terminal") && shape.message.is_none() {
            named_by_its_file(&mut shape, &tag);
        }
        // A talk's own component: what can be done with your library, said first.
        if tag.name != "Text" {
            shape.library = document.read(cx).library_actions(&tag.name);
            if let Some(offer) = &shape.library.update {
                let said = offered(offer);
                shape.message = Some(match shape.message.take() {
                    Some(message) => format!("{said} {message}"),
                    None => said,
                });
            }
        }
        shape.tag = Some(tag.name.clone());
        let values = Values(shape.specs.iter().filter_map(|spec| Some((spec.attr.clone(), tag.attr(&spec.attr)?.to_string()))).collect());
        (shape, values)
    }

    /// The component in a line the form is for, kept while one of its fields has the keyboard
    /// though typing has ended, as by the click that gave it the keyboard, if it's still there.
    fn kept_inline(&self, document: &Entity<Document>, cx: &App) -> Option<KeptInline> {
        let form = self.form.as_ref().filter(|_| self.form_has_keyboard)?;
        let Subject::Inline { thing, resume } = &form.target else {
            return None;
        };
        let document = document.read(cx);
        let tag = find_tag(document.talk(), thing.slide, &thing.source)?.clone();
        (document.text().is_none() && thing.slide == document.current()).then(|| (thing.clone(), tag, *resume, form.shape.pick))
    }

    /// The talk's pictures, for a video's still, as last read: they're read again off the
    /// window's thread for each thing picked, and each time a file is added to the talk, and the
    /// panel is drawn again once they're in.
    fn talk_pictures(&mut self, document: &Entity<Document>, pick: u64, cx: &mut Context<Self>) -> Vec<String> {
        let wanted = (pick, document.read(cx).files_added_stamp());
        if self.pictures.read_for != Some(wanted) && self.pictures.reading != Some(wanted) {
            self.pictures.reading = Some(wanted);
            let read = document.read(cx).picture_files();
            cx.spawn(async move |this, cx| {
                let found = cx.background_spawn(async move { read() }).await;
                this.update(cx, |this, cx| {
                    if this.pictures.reading == Some(wanted) {
                        this.pictures = Pictures { read_for: Some(wanted), reading: None, found };
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
        self.pictures.found.clone()
    }

    /// What the panel shows for several things selected on the slide shown, which is how many,
    /// or for one area: its name, and the fields that place it.
    fn several_or_area(&mut self, document: &Entity<Document>, cx: &mut Context<Self>) -> Option<(Shape, Subject, Values)> {
        let (selection, pick) = {
            let document = document.read(cx);
            (document.selection().filter(|selection| selection.slide == document.current())?.clone(), document.selection_pick())
        };
        if selection.things.len() > 1 {
            let heading = format!("{} things selected", selection.things.len());
            return Some((Shape { pick, tag: None, heading, message: None, specs: Vec::new(), library: LibraryActions::default() }, Subject::Several, Values::default()));
        }
        let name = selection.one_region()?.to_string();
        let slide = selection.slide;
        let moved = document.update(cx, |document, _| document.text_layout(slide).region(&name).map(|area| area.moved))?;
        let specs: Vec<Spec> = Spec::place().collect();
        let values = {
            let talk = document.read(cx).talk();
            let settings = talk.slides.get(slide)?;
            Values(specs.iter().filter_map(|spec| Some((spec.attr.clone(), region_value(settings, &name, &spec.attr)?.to_string()))).collect())
        };
        let heading = format!("{} area", selection::area_name(&name));
        let shape = Shape { pick, tag: None, heading, message: None, specs, library: LibraryActions::default() };
        Some((shape, Subject::Area { slide, name, moved }, values))
    }

    /// The schema of `tag`, the tag of the thing picked `pick`, looked up again only once
    /// something about it could have changed.
    fn schema(&mut self, document: &Entity<Document>, pick: u64, tag: &str, cx: &mut Context<Self>) -> Option<ComponentSchema> {
        let components = document.read(cx).components().to_vec();
        if let Some(looked_up) = &self.looked_up
            && looked_up.pick == pick
            && looked_up.tag == tag
            && looked_up.components == components
        {
            return looked_up.schema.clone();
        }
        let schema = document.update(cx, |document, _| document.schema_of(tag));
        self.looked_up = Some(LookedUp { pick, tag: tag.to_string(), components, schema: schema.clone() });
        schema
    }

    /// The form for `shape`: its fields, and what they hear from.
    pub(super) fn build_form(&mut self, shape: Shape, target: Subject, window: &mut Window, cx: &mut Context<Self>) -> Form {
        let mut subscriptions = Vec::new();
        let mut fields = Vec::new();
        let tag = shape.tag.clone().unwrap_or_default();
        for (index, spec) in shape.specs.iter().enumerate() {
            let widget = match &spec.kind {
                Kind::Text | Kind::Number { .. } => {
                    // A number field takes whatever's typed, a comma for the decimal mark too, and
                    // says what it can't take once it's committed.
                    let input = cx.new(|cx| InputState::new(window, cx).mask_pattern(MaskPattern::None));
                    subscriptions.push(cx.subscribe_in(&input, window, move |this, _, event: &InputEvent, window, cx| {
                        match event {
                            InputEvent::PressEnter { .. } => this.commit(index, true, window, cx),
                            InputEvent::Blur => this.commit(index, false, window, cx),
                            // Typing in it again takes back what was said of it.
                            InputEvent::Change => this.clear_problem(index, cx),
                            _ => {}
                        }
                    }));
                    if matches!(spec.kind, Kind::Number { .. }) {
                        subscriptions.push(cx.subscribe_in(&input, window, move |this, _, event: &NumberInputEvent, window, cx| {
                            let NumberInputEvent::Step(action) = event;
                            this.step(index, *action == StepAction::Increment, window, cx);
                        }));
                    }
                    Widget::Input(input)
                }
                Kind::Flag => Widget::Flag,
                Kind::Color => {
                    let picker = cx.new(|cx| ColorPickerState::new(window, cx));
                    let attr = spec.attr.clone();
                    let optional = spec.optional;
                    subscriptions.push(cx.subscribe_in(&picker, window, move |this, picker, event: &ColorPickerEvent, _, cx| {
                        let ColorPickerEvent::Change(color) = event;
                        match color {
                            // A drag of the sliders is one change, given once the picker closes.
                            Some(color) if picker.read(cx).is_open() => this.hold_color(&attr, Some(written_color(*color)), cx),
                            // A colour chosen from the swatches, which closes the picker, writes its name.
                            Some(color) => {
                                this.hold_color(&attr, None, cx);
                                let chosen = chosen_color(&this.swatches(cx), *color);
                                this.write_color(&attr, &chosen, cx);
                            }
                            None if optional => {
                                this.write(&attr, None, cx).ok();
                            }
                            None => {}
                        }
                        cx.notify();
                    }));
                    let attr = spec.attr.clone();
                    subscriptions.push(cx.observe(&picker, move |this, picker, cx| {
                        if !picker.read(cx).is_open() {
                            this.give_held_color(&attr, cx);
                        }
                    }));
                    Widget::Color { picker, held: None }
                }
                Kind::Choice(options) => {
                    let choices: Vec<Choice> = options
                        .iter()
                        .map(|option| Choice { value: option.clone(), title: labels::choice(&tag, &spec.attr, option).into() })
                        .collect();
                    let items = choices.clone();
                    let select = cx.new(|cx| SelectState::new(items, None, window, cx));
                    let attr = spec.attr.clone();
                    subscriptions.push(cx.subscribe_in(&select, window, move |this, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
                        let SelectEvent::Confirm(Some(value)) = event else {
                            return;
                        };
                        this.choose(&attr, value, window, cx);
                    }));
                    Widget::Choice { select, choices }
                }
                Kind::Still(pictures) => {
                    let first = Choice { value: String::new(), title: FIRST_FRAME.into() };
                    let choices: Vec<Choice> = std::iter::once(first)
                        .chain(pictures.iter().map(|path| Choice { value: path.clone(), title: file_name(path).to_string().into() }))
                        .collect();
                    let select = cx.new(|cx| SelectState::new(choices.clone(), None, window, cx));
                    let attr = spec.attr.clone();
                    subscriptions.push(cx.subscribe_in(&select, window, move |this, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
                        let SelectEvent::Confirm(Some(value)) = event else {
                            return;
                        };
                        this.choose(&attr, value, window, cx);
                    }));
                    Widget::Choice { select, choices }
                }
                Kind::File(_) => Widget::File,
                Kind::Icon => {
                    let picker = cx.new(|cx| IconPicker::new(window, cx));
                    let attr = spec.attr.clone();
                    subscriptions.push(cx.subscribe(&picker, move |this, _, picked: &IconPicked, cx| {
                        this.write(&attr, Some(picked.0), cx).ok();
                        cx.notify();
                    }));
                    // It opens and closes in the panel's drawing.
                    subscriptions.push(cx.observe(&picker, |_, _, cx| cx.notify()));
                    Widget::Icon(picker)
                }
            };
            fields.push(Field { spec: spec.clone(), widget, shown: String::new(), problem: None });
        }
        Form { shape, target, fields, _subscriptions: subscriptions }
    }

    /// Shows in every field what `values` has, but in a text or number field that has the keyboard.
    pub(super) fn follow_talk(&mut self, values: &Values, window: &mut Window, cx: &mut Context<Self>) {
        let theme = self.theme(cx);
        let Some(form) = &mut self.form else {
            return;
        };
        for field in &mut form.fields {
            let value = values.get(&field.spec.attr);
            match &field.widget {
                Widget::Input(input) => {
                    // What was typed and refused stays, with why, until it's typed in again or
                    // Escape puts the talk's value back; what was typed and not yet committed,
                    // as the keyboard leaves the field, stays for the commit.
                    let typed = input.read(cx).value().as_ref() != field.shown;
                    if field.problem.is_some() || typed || input.read(cx).focus_handle(cx).is_focused(window) {
                        continue;
                    }
                    let wanted = value.unwrap_or_default();
                    if input.read(cx).value().as_ref() != wanted {
                        let wanted = SharedString::from(wanted.to_string());
                        input.update(cx, |input, cx| input.set_value(wanted, window, cx));
                    }
                    field.shown = wanted.to_string();
                    field.problem = None;
                }
                Widget::Color { picker, held } => {
                    if picker.read(cx).is_open() || held.is_some() {
                        continue;
                    }
                    let wanted = value.and_then(|value| picker_color_in(value, &theme));
                    if picker.read(cx).value().map(written_color) != wanted.map(written_color) {
                        picker.update(cx, |picker, cx| match wanted {
                            Some(wanted) => picker.set_value(wanted, window, cx),
                            None => picker.clear_value(window, cx),
                        });
                    }
                }
                Widget::Choice { select, choices } => {
                    // A video with no still of its own shows its first frame.
                    let value = if matches!(field.spec.kind, Kind::Still(_)) { Some(value.unwrap_or_default()) } else { value };
                    // An unknown value of a choice that has to be given draws as its first.
                    let at = value
                        .and_then(|value| choices.iter().position(|choice| choice.value == value))
                        .or_else(|| (!field.spec.optional && !choices.is_empty()).then_some(0))
                        .map(IndexPath::new);
                    if select.read(cx).selected_index(cx) != at {
                        select.update(cx, |select, cx| select.set_selected_index(at, window, cx));
                    }
                }
                Widget::Flag | Widget::File | Widget::Icon(_) => {}
            }
        }
    }
}

/// What the form says of an update from your library: that there's one, whether the talk's
/// copy was changed, and whether the library's has to be built first.
fn offered(offer: &UpdateOffer) -> String {
    let mut said = vec![update::newer(&offer.tag)];
    if offer.changed {
        said.push(update::CHANGED_SINCE.to_string());
    }
    if !offer.ready {
        said.push(crate::palette::BUILD_IT_FIRST.to_string());
    }
    said.join(" ")
}

/// What a 3D model's form calls how its box is turned on the slide, which other things' forms
/// call Turn.
const ROTATION: &str = "Rotation";

/// A video's form, from what its component's arguments gave: its still is chosen from
/// `pictures`, the talk's, or its first frame, and its file is named above its fields.
fn video_form(shape: &mut Shape, tag: &slides_format::Tag, mut pictures: Vec<String>) {
    // One written by hand that isn't among them is still shown, as it's named.
    if let Some(poster) = tag.attr("poster").filter(|poster| !poster.trim().is_empty() && !pictures.iter().any(|picture| picture == poster)) {
        pictures.push(poster.to_string());
    }
    for spec in &mut shape.specs {
        if spec.attr == "poster" {
            spec.kind = Kind::Still(pictures.clone());
        }
    }
    named_by_its_file(shape, tag);
}

/// Names the file of a video's, a model's or a terminal recording's form above its fields. One with no file says so
/// below, in place of its name.
fn named_by_its_file(shape: &mut Shape, tag: &slides_format::Tag) {
    let src = tag.attr("src").unwrap_or_default().trim();
    shape.message = (!src.is_empty()).then(|| file_name(src).to_string());
}

/// How big a table with `rows` is, as the Insert tab's grid counts: the heading row's columns,
/// and the rows under it, such as "3 columns, 4 rows", or "3 columns, no rows" for a heading
/// row alone.
fn table_size(rows: &[Vec<Vec<Span>>]) -> String {
    let columns = rows.first().map_or(0, Vec::len);
    let counted = |count: usize, one: &str, many: &str| match count {
        0 => format!("no {many}"),
        1 => format!("1 {one}"),
        count => format!("{count} {many}"),
    };
    format!("{}, {}", counted(columns, "column", "columns"), counted(rows.len().saturating_sub(1), "row", "rows"))
}

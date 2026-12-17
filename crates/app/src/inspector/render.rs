//! Drawing the panel.

use super::*;

impl Inspector {
    /// A 3D model's or a map's views, one a click in the show: how many there are, a button adding
    /// the view it's shown from while it's turned or moved, and one taking them away.
    fn views_group(&self, views: ModelViews, cx: &mut Context<Self>) -> AnyElement {
        let ModelViews { count, written, turned, map } = views;
        let tooltip = if map {
            "Move the map, then add the view it's shown from: each click in the show goes on to the next"
        } else {
            "Turn the model, then add the view it's shown from: each click in the show goes on to the next"
        };
        let counted = SharedString::from(labels::views_counted(count));
        v_flex()
            .gap_1()
            .child(div().pt_2().text_xs().font_weight(FontWeight::SEMIBOLD).child("Views"))
            .child(
                div()
                    .id(INSPECTOR_MODEL_VIEWS_ID)
                    .test_support()
                    .aria_label(counted.clone())
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(counted),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new(INSPECTOR_ADD_VIEW_ID)
                            .small()
                            .label("Add this view")
                            .tooltip(tooltip)
                            .disabled(!turned)
                            .on_click(cx.listener(|this, _, _, cx| this.add_view(cx))),
                    )
                    .child(
                        Button::new(INSPECTOR_CLEAR_VIEWS_ID)
                            .small()
                            .label("Clear views")
                            .disabled(!written)
                            .on_click(cx.listener(|this, _, _, cx| this.clear_views(cx))),
                    ),
            )
            .into_any_element()
    }
}

impl Inspector {
    /// What the form of a talk's own component offers to do with your library: *Update*, off
    /// until the library's is built, and *Show changes*, while it has a newer one; *Add to my
    /// library*, for one that isn't a copy of one of its.
    fn library_row(&self, actions: &LibraryActions, cx: &mut Context<Self>) -> Option<AnyElement> {
        if actions.update.is_none() && !actions.add {
            return None;
        }
        let button = |id: &'static str, label: &'static str| {
            Button::new(id).small().label(label).on_click(cx.listener(move |this, _, window, cx| this.library_clicked(id, window, cx)))
        };
        let row = h_flex().gap_2().flex_wrap();
        let row = match &actions.update {
            Some(offer) => row
                .child(button(INSPECTOR_UPDATE_ID, "Update").disabled(!offer.ready))
                .child(button(INSPECTOR_SHOW_CHANGES_ID, "Show changes")),
            None => row,
        };
        Some(row.when(actions.add, |row| row.child(button(INSPECTOR_ADD_TO_LIBRARY_ID, "Add to my library"))).into_any_element())
    }
}

impl Render for Inspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.form_has_keyboard = self.has_any_keyboard(window, cx);
        let subject = self.subject(cx);
        let values = match subject {
            Some((shape, target, values)) => {
                match &mut self.form {
                    Some(form) if form.shape == shape => form.target = target,
                    _ => {
                        self.drop_form(cx);
                        self.form = Some(self.build_form(shape, target, window, cx));
                    }
                }
                values
            }
            None => {
                self.drop_form(cx);
                Values::default()
            }
        };
        self.follow_talk(&values, window, cx);
        let (facts, video_problem) = self.video_said(cx);
        let model = self.model_said(cx);
        let (terminal_facts, terminal_problem) = self.terminal_said(cx);
        for image in self.retired.drain(..) {
            window.drop_image(image).ok();
        }
        let panel = v_flex()
            .id(INSPECTOR_ID)
            .test_support()
            .key_context(INSPECTOR_CONTEXT)
            .w(INSPECTOR_WIDTH)
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .p_3()
            .gap_3()
            .border_l_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            // What's typed in a field is written before a click anywhere else does anything.
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.commit_typing(window, cx)))
            // Tab goes from field to field.
            .capture_action(cx.listener(|this, _: &input::IndentInline, window, cx| {
                if this.focus_along(false, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &input::OutdentInline, window, cx| {
                if this.focus_along(true, window, cx) {
                    cx.stop_propagation();
                }
            }));
        let Some(form) = &self.form else {
            return panel.child(
                div()
                    .id(INSPECTOR_MESSAGE_ID)
                    .test_support()
                    .aria_label(NOTHING_SELECTED)
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(NOTHING_SELECTED),
            );
        };
        let heading = SharedString::from(form.shape.heading.clone());
        let message = form.shape.message.clone().map(SharedString::from);
        let library_row = self.library_row(&form.shape.library.clone(), cx);
        // A table's rows and columns, while it's selected or the caret is in one of its cells.
        let table = self.document.as_ref().and_then(|document| {
            let document = document.read(cx);
            document.table_here().filter(|here| here.slide == document.current())
        });
        let table = table.map(|here| table_tools::inspector_group(&here, cx));
        let mut settings = Vec::new();
        let mut place = Vec::new();
        for (index, field) in form.fields.iter().enumerate() {
            let element = self.field_element(index, field, &values, window, cx);
            if field.spec.place { place.push(element) } else { settings.push(element) }
        }
        let muted = cx.theme().muted_foreground;
        let project = (form.shape.tag.as_deref() == Some(slides_engine::WEB_TAG) && matches!(form.target, Subject::Thing(_))).then(|| {
            Button::new(INSPECTOR_WEB_PAGE_ID)
                .small()
                .label("Set up from a project…")
                .tooltip("Choose a folder, a Dockerfile or a compose file, and see how it can be started")
                .on_click(|_, window, cx| window.dispatch_action(crate::web_page_tool::ChangeWebPage.boxed_clone(), cx))
        });
        let runs = (form.shape.tag.as_deref() == Some("Terminal") && matches!(form.target, Subject::Thing(_))).then(|| {
            Button::new(INSPECTOR_LIVE_TERMINAL_ID)
                .small()
                .label("Choose what it runs…")
                .tooltip("Write a command, or choose a project and see what could be run from it")
                .on_click(|_, window, cx| window.dispatch_action(crate::live_terminal_tool::ChangeLiveTerminal.boxed_clone(), cx))
        });
        // An area moved from where its layout has it can be put back.
        let put_back = match &form.target {
            Subject::Area { moved, .. } => Some(
                Button::new(INSPECTOR_PUT_BACK_ID)
                    .small()
                    .label("Put back")
                    .disabled(!moved)
                    .on_click(cx.listener(|this, _, _, cx| this.put_area_back(cx))),
            ),
            _ => None,
        };
        panel
            .child(
                div()
                    .id(INSPECTOR_HEADING_ID)
                    .test_support()
                    .aria_label(heading.clone())
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(heading),
            )
            .when_some(message, |this, message| {
                this.child(
                    div()
                        .id(INSPECTOR_MESSAGE_ID)
                        .test_support()
                        .aria_label(message.clone())
                        .text_sm()
                        .text_color(muted)
                        .child(message),
                )
            })
            .children(library_row)
            .children(project)
            .children(runs)
            .when_some(facts.map(SharedString::from), |this, facts| {
                this.child(
                    div()
                        .id(INSPECTOR_VIDEO_FACTS_ID)
                        .test_support()
                        .aria_label(facts.clone())
                        .text_sm()
                        .text_color(muted)
                        .child(facts),
                )
            })
            .when_some(video_problem.map(SharedString::from), |this, problem| {
                this.child(
                    div()
                        .id(INSPECTOR_VIDEO_PROBLEM_ID)
                        .test_support()
                        .aria_label(problem.clone())
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(problem),
                )
            })
            .when_some(model.facts.map(SharedString::from), |this, facts| {
                this.child(
                    div()
                        .id(INSPECTOR_MODEL_FACTS_ID)
                        .test_support()
                        .aria_label(facts.clone())
                        .text_sm()
                        .text_color(muted)
                        .child(facts),
                )
            })
            .when_some(model.problem.map(SharedString::from), |this, problem| {
                this.child(
                    div()
                        .id(INSPECTOR_MODEL_PROBLEM_ID)
                        .test_support()
                        .aria_label(problem.clone())
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(problem),
                )
            })
            .when_some(terminal_facts.map(SharedString::from), |this, facts| {
                this.child(
                    div()
                        .id(INSPECTOR_TERMINAL_FACTS_ID)
                        .test_support()
                        .aria_label(facts.clone())
                        .text_sm()
                        .text_color(muted)
                        .child(facts),
                )
            })
            .when_some(terminal_problem.map(SharedString::from), |this, problem| {
                this.child(
                    div()
                        .id(INSPECTOR_TERMINAL_PROBLEM_ID)
                        .test_support()
                        .aria_label(problem.clone())
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(problem),
                )
            })
            .children(table)
            .children(settings)
            .when_some(model.views, |this, views| this.child(self.views_group(views, cx)))
            .when(!place.is_empty(), |this| {
                this.child(div().pt_2().text_xs().font_weight(FontWeight::SEMIBOLD).child("Place"))
                    .children(place)
            })
            .children(put_back)
    }
}

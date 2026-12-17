//! The talk's own components, and the palette that offers them, with those of your library.

use std::collections::HashMap;
use std::rc::Rc;

use slides_engine::TalkComponents;

use super::*;
use super::clipboard::ComponentBrought;
use crate::history::FileSwap;
use crate::library::update::{UpdateOffer, offer_from};
use crate::library::{Example, Library, LibraryCopy, LibraryEntry, LibraryFile, component_comment, component_example};

/// What the form of one of the talk's components offers to do with your library.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LibraryActions {
    /// An update of the talk's copy to your library's newer one.
    pub update: Option<UpdateOffer>,
    /// Whether it can be added to your library: it isn't a copy of one of its components, or
    /// it is but was changed since it was copied, or the library no longer has the one it was
    /// copied from; and the library's component of its name isn't the same source.
    pub add: bool,
}

/// What [`LibraryActions`] are worked out for: the component, the state of the talk's files as
/// the deck and the files added say, and the library offered.
pub(crate) type ActionsKey = (String, u64, u64, u64);

/// What Undo shows for an update of `tag` from your library. Each is made once and kept, as
/// Undo's names live as long as the app, and a talk has only so many components.
fn update_label(tag: &str) -> &'static str {
    static LABELS: std::sync::Mutex<BTreeSet<&'static str>> = std::sync::Mutex::new(BTreeSet::new());
    let label = format!("Update {tag}");
    let mut labels = LABELS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(known) = labels.get(label.as_str()) {
        return known;
    }
    let made: &'static str = Box::leak(label.into_boxed_str());
    labels.insert(made);
    made
}

/// Your library as the window offers it to the talk's palette.
pub(crate) struct OfferedLibrary {
    root: PathBuf,
    /// Its id, which a talk's copy of one of its components records.
    id: String,
    entries: Vec<LibraryEntry>,
    /// Changes each time another library, or other entries of it, are offered.
    version: u64,
    /// Its builds, looked at once the first of their schemas is wanted.
    components: Option<TalkComponents>,
    /// What each of its components loaded takes: `None` if its build doesn't work.
    schemas: HashMap<String, Option<ComponentSchema>>,
}

impl Document {
    /// The talk's own components, and whether each is built.
    pub fn components(&self) -> &[ComponentInfo] {
        self.deck.components()
    }

    /// What's wrong with the talk's own components, as found when they were last looked at.
    pub fn component_problems(&self) -> &[Diagnostic] {
        self.deck.component_problems()
    }

    /// Looks at the talk's components again, after a build or a change to one of them.
    pub fn reload_components(&mut self) -> Reload {
        let changed = self.deck.refresh_components();
        if changed.is_empty() {
            Reload::Unchanged
        } else {
            self.components_looked_at();
            Reload::Changed(changed)
        }
    }

    /// What the component palette offers: a chart first, then the talk's own components in name
    /// order, each with how built it is, then those of your library the talk has none of by
    /// that name. The tags with tools of their own aren't in it. It's worked out as the talk's
    /// components or your library change, not each time it's asked for.
    pub fn palette(&mut self) -> Vec<PaletteEntry> {
        self.palette.clone()
    }

    /// Lists the palette again from the talk's components as they are now: which there are and
    /// how built each is. Nothing is loaded: what each takes is known only once its build is.
    pub(super) fn components_looked_at(&mut self) {
        let deck = &self.deck;
        let listed = guarded(|| {
            let own: Vec<String> = deck.components().iter().map(|info| info.tag.clone()).collect();
            let theirs = deck.available_components().into_iter().filter(|tag| own.contains(tag) && !LISTED_BUILT_INS.contains(&tag.as_str()));
            LISTED_BUILT_INS.iter().map(|tag| tag.to_string()).chain(theirs).collect::<Vec<_>>()
        });
        let mut entries: Vec<PaletteEntry> = listed.unwrap_or_default().iter().map(|tag| self.palette_entry(tag)).collect();
        if let Some(library) = &self.library {
            let own = self.deck.components();
            let theirs = library.entries.iter().filter(|entry| {
                !own.iter().any(|info| info.tag == entry.tag)
                    && !LISTED_BUILT_INS.contains(&entry.tag.as_str())
                    && !guarded(|| self.deck.is_built_in(&entry.tag)).unwrap_or(true)
            });
            let theirs: Vec<PaletteEntry> = theirs.filter_map(|entry| self.library_entry(&entry.tag)).collect();
            entries.extend(theirs);
        }
        self.palette = entries;
    }

    /// Offers `entries`, the components of `library` as last looked at, in the palette after the
    /// talk's own; or none, with no library. Nothing is read unless they're different from those
    /// offered already.
    pub fn offer_library(&mut self, library: Option<&Library>, entries: &[LibraryEntry]) {
        let same = match (&self.library, library) {
            (None, None) => true,
            (Some(offered), Some(library)) => offered.root == library.root() && offered.id == library.id() && offered.entries == entries,
            _ => false,
        };
        if same {
            return;
        }
        let version = self.library.as_ref().map_or(0, |offered| offered.version) + 1;
        self.library = library.map(|library| OfferedLibrary {
            root: library.root().to_path_buf(),
            id: library.id().to_string(),
            entries: entries.to_vec(),
            version,
            components: None,
            schemas: HashMap::new(),
        });
        self.components_looked_at();
    }

    /// The palette's entry for `tag` of your library, as far as is known without loading anything.
    fn library_entry(&self, tag: &str) -> Option<PaletteEntry> {
        let library = self.library.as_ref()?;
        let entry = library.entries.iter().find(|entry| entry.tag == tag)?;
        let (takes_content, loading) = match library.schemas.get(tag) {
            Some(Some(schema)) => (schema.children, false),
            Some(None) => (false, false),
            None => (false, entry.state == ComponentState::UpToDate && !self.palette_given_up.contains(tag)),
        };
        Some(PaletteEntry {
            tag: tag.to_string(),
            label: palette::label(tag),
            ours: false,
            state: Some(entry.state),
            takes_content,
            loading,
            library: true,
            about: entry.comment.clone(),
        })
    }

    /// Loads the build of `tag` of your library, to know what it takes.
    fn load_library_schema(&mut self, tag: &str) {
        let Some(library) = self.library.as_mut() else {
            return;
        };
        let root = library.root.clone();
        let components = library.components.get_or_insert_with(|| TalkComponents::scan(Rc::new(FolderFiles::new(root))));
        let schema = guarded(|| components.schema(tag)).ok().flatten().filter(|schema| schema.name == tag);
        library.schemas.insert(tag.to_string(), schema);
    }

    /// The palette's entry for `tag`, as far as is known without loading anything.
    fn palette_entry(&self, tag: &str) -> PaletteEntry {
        let state = self.deck.components().iter().find(|info| info.tag == tag).map(|info| info.state);
        let (takes_content, loading) = match self.deck.loaded_schema(tag) {
            SchemaLoad::Loaded(schema) => (schema.children, false),
            SchemaLoad::Failed => (false, false),
            _ => (false, state != Some(ComponentState::NeedsBuilding) && !self.palette_given_up.contains(tag)),
        };
        let about = match state {
            Some(_) => self.component_source(tag).and_then(|source| component_comment(std::str::from_utf8(&source).ok()?)),
            None => (tag == "Chart").then(|| palette::ABOUT_CHART.to_string()),
        };
        PaletteEntry { tag: tag.to_string(), label: palette::label(tag), ours: state.is_some(), state, takes_content, loading, library: false, about }
    }

    /// Starts an opening of the palette: each of its components whose build isn't loaded yet is
    /// to be, by [`Self::palette_step`], with a budget of its own.
    pub fn begin_palette(&mut self) {
        self.palette_given_up.clear();
        self.components_looked_at();
    }

    /// Loads the build of the first of the palette's components still loading, and fills in its
    /// entry: one module at a time, which the sandbox holds to a quarter of a second of running.
    /// Says whether any is still loading.
    pub fn palette_step(&mut self) -> bool {
        let Some(at) = self.palette.iter().position(|entry| entry.loading) else {
            return false;
        };
        let (tag, library) = (self.palette[at].tag.clone(), self.palette[at].library);
        let started = Instant::now();
        if library {
            self.load_library_schema(&tag);
        } else {
            let deck = &mut self.deck;
            let _ = guarded(|| deck.component_schema(&tag));
        }
        self.palette_longest_step = self.palette_longest_step.max(started.elapsed());
        if !library && let SchemaLoad::NotLoaded = self.deck.loaded_schema(&tag) {
            // Nothing could be loaded for it: it isn't tried again this opening.
            self.palette_given_up.insert(tag.clone());
        }
        // One of your library's taken out of what's offered meanwhile isn't listed.
        let entry = if library { self.library_entry(&tag) } else { Some(self.palette_entry(&tag)) };
        match entry {
            Some(entry) => self.palette[at] = entry,
            None => {
                self.palette.remove(at);
            }
        }
        self.palette.iter().any(|entry| entry.loading)
    }

    /// Stops loading for this opening of the palette: what isn't loaded yet is listed as it is,
    /// to be loaded if it's chosen.
    pub fn give_up_palette(&mut self) {
        let loading: Vec<String> = self.palette.iter().filter(|entry| entry.loading).map(|entry| entry.tag.clone()).collect();
        self.palette_given_up.extend(loading);
        self.components_looked_at();
    }

    /// The longest one [`Self::palette_step`] has taken, for tests.
    #[doc(hidden)]
    pub fn palette_longest_step(&self) -> Duration {
        self.palette_longest_step
    }

    /// How many of the talk's modules have been loaded, or tried, for tests.
    #[doc(hidden)]
    pub fn modules_loaded(&self) -> usize {
        self.deck.modules_loaded()
    }

    /// Puts the component `tag` from the palette on the current slide, as one step named "Insert
    /// component", and selects it: written with what [`palette::starting_attrs`] gives, as big
    /// as the example in its comment or [`COMPONENT_SIZE`], and, if it takes content, with the
    /// words of that example. One the
    /// palette doesn't offer, or one with no build, puts nothing there. One whose build can't
    /// be loaded is refused. Nothing is built. While the caret is in a paragraph, a heading or a
    /// list item, one that isn't interactive or built in goes in its line instead, at the caret,
    /// with the caret in its words if it takes words, and typing goes on.
    pub fn insert_component(&mut self, tag: &str) -> Result<Vec<usize>, EditRefused> {
        let listed = self.palette.iter().any(|entry| !entry.library && entry.tag == tag && entry.state != Some(ComponentState::NeedsBuilding));
        if !listed {
            return Ok(Vec::new());
        }
        let deck = &mut self.deck;
        let schema = guarded(|| deck.component_schema(tag))?;
        if let Some(at) = self.palette.iter().position(|entry| !entry.library && entry.tag == tag) {
            self.palette[at] = self.palette_entry(tag);
        }
        let schema = schema.ok_or(EditRefused::ComponentNotLoaded)?;
        let source = self.component_source(tag);
        let example = source.as_deref().and_then(|source| component_example(std::str::from_utf8(source).ok()?, tag));
        let attrs = palette::starting_attrs(&schema, &self.deck.theme(), example.as_ref());
        let attrs: Vec<(&str, &str)> = attrs.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        // While the caret is in a line of text, one that can go in a line goes there.
        if self.caret_takes_a_component() && !schema.interactive && !guarded(|| self.deck.is_built_in(tag)).unwrap_or(true) {
            let head = inline_head(tag, &attrs, schema.children).ok_or(EditRefused::CouldNotBeMade)?;
            return self.text_step(INSERT_COMPONENT, |edit| edit.insert_element(head, schema.children));
        }
        let words = example.as_ref().and_then(|example| example.body.as_deref()).unwrap_or_default();
        let body = schema.children.then_some(words);
        let size = example.as_ref().and_then(Example::size).unwrap_or(COMPONENT_SIZE);
        self.insert_sized(INSERT_COMPONENT, tag, &attrs, size, body)
    }

    /// Whether the caret of the text being typed is in a paragraph, a heading or a list item a
    /// component can be put in a line of: not in a table's cell, nor in a new box not yet written.
    fn caret_takes_a_component(&self) -> bool {
        self.editing.as_ref().is_some_and(|editing| editing.slide == self.current && !matches!(editing.flow, FlowKey::Cell { .. } | FlowKey::NewBox { .. }))
    }

    /// Puts `copy`, a component of your library, on the current slide as
    /// [`Self::insert_component`] does, as one step named "Insert component", once the talk is
    /// given a copy of it: its source and build are added as
    /// [`Self::bring_component`] says, kept with the files added until a save, and its build is
    /// entered in the talk's index with where it came from. Refused, with nothing added, if it
    /// has the name of a built-in, or the talk has a different component of its name or in its
    /// file; if the talk has the same one, that's put there. Nothing is built.
    pub fn insert_from_library(&mut self, copy: &LibraryCopy) -> Result<Vec<usize>, EditRefused> {
        if guarded(|| self.deck.is_built_in(&copy.tag))? {
            return Err(EditRefused::BuiltInName);
        }
        let named = std::str::from_utf8(&copy.source).ok().and_then(slides_components::component_tag);
        if named.as_deref() != Some(copy.tag.as_str()) {
            return Err(EditRefused::ComponentNotLoaded);
        }
        let build = Some((copy.build.to_vec(), Some(copy.origin.source_hash.clone())));
        match self.bring_component(&copy.file, copy.source.to_vec(), build, Some(copy.origin.clone())) {
            ComponentBrought::Added { built: true } | ComponentBrought::Had => {}
            ComponentBrought::BuiltIn => return Err(EditRefused::BuiltInName),
            ComponentBrought::Different(_) => return Err(EditRefused::different_component(&palette::label(&copy.tag))),
            ComponentBrought::Added { built: false } | ComponentBrought::LeftOut => return Err(EditRefused::ComponentNotLoaded),
        }
        let changed = self.insert_component(&copy.tag)?;
        if changed.is_empty() {
            return Err(EditRefused::ComponentNotLoaded);
        }
        Ok(changed)
    }

    /// What the form of the talk's component `tag` offers to do with your library, as offered: to
    /// update it, when the library has a newer one of the one it was copied from, as
    /// [`crate::library::update::offer`] says, and to add it, when it isn't a copy of one of the
    /// library's. Nothing for a tag that's none of the talk's own components with a source, or
    /// with no library. Worked out again only once the talk's files or the library offered
    /// change, as it's asked each time the form is drawn.
    pub fn library_actions(&self, tag: &str) -> LibraryActions {
        let Some(library) = &self.library else {
            return LibraryActions::default();
        };
        let key = (tag.to_string(), self.deck.files_generation(), self.added.stamp(), library.version);
        if let Some((known, actions)) = &*self.library_actions.borrow()
            && *known == key
        {
            return actions.clone();
        }
        let actions = self.work_out_library_actions(tag, library);
        *self.library_actions.borrow_mut() = Some((key, actions.clone()));
        actions
    }

    fn work_out_library_actions(&self, tag: &str, library: &OfferedLibrary) -> LibraryActions {
        let Some(source_path) = self.own_source(tag) else {
            return LibraryActions::default();
        };
        let entry = self.index_entry(tag);
        let source = self.files.read(&source_path);
        let talks = source.as_deref().map(source_hash);
        let origin = entry.as_ref().and_then(|entry| entry.origin.as_ref()).filter(|origin| origin.library == library.id);
        let update = entry
            .as_ref()
            .filter(|_| origin.is_some())
            .and_then(|entry| offer_from(&library.id, &library.entries, entry, source.as_deref()?));
        // A copy of one of the library's is given back once it was changed, or the library no
        // longer has what it was copied from; nothing is added that the library has already.
        let given_back = origin.is_none_or(|origin| {
            talks.as_ref() != Some(&origin.source_hash) || !library.entries.iter().any(|theirs| theirs.tag == origin.name)
        });
        let same = library.entries.iter().any(|theirs| theirs.tag == tag && Some(&theirs.source_hash) == talks.as_ref());
        LibraryActions { update, add: given_back && !same }
    }

    /// Where the source of the talk's own component `tag` is, if it has one.
    fn own_source(&self, tag: &str) -> Option<String> {
        let info = self.deck.components().iter().find(|info| info.tag == tag)?;
        let stem = info.file.strip_prefix("components/")?.strip_suffix(".rs")?;
        slides_components::safe_stem(stem).then(|| info.file.clone())
    }

    /// The talk's index entry for `tag`, as its files give it, with any entered or replaced.
    fn index_entry(&self, tag: &str) -> Option<BuildEntry> {
        added_files::build_index(&*self.files)?.components.into_iter().find(|entry| entry.tag == tag)
    }

    /// Where the talk's copy of its component `tag` was copied from, if it says.
    pub fn copied_from(&self, tag: &str) -> Option<Origin> {
        self.index_entry(tag)?.origin
    }

    /// The source of the talk's own component `tag`, as the talk reads it now.
    pub fn component_source(&self, tag: &str) -> Option<Vec<u8>> {
        self.files.read(&self.own_source(tag)?)
    }

    /// The talk's own component `tag`, to add to your library: its source, and its build if the
    /// talk's index says it was built from that source as it is.
    pub fn library_file(&self, tag: &str) -> Option<LibraryFile> {
        let source_path = self.own_source(tag)?;
        let source = self.files.read(&source_path)?;
        let stem = source_path.strip_prefix("components/")?.strip_suffix(".rs")?.to_string();
        let hash = source_hash(&source);
        let build = self
            .index_entry(tag)
            .filter(|entry| entry.source_hash == hash && slides_components::safe_stem(&entry.file))
            .and_then(|entry| self.files.read(&format!("build/{}.wasm", entry.file)));
        Some(LibraryFile { tag: tag.to_string(), file: stem, source, build })
    }

    /// Replaces the talk's copy of a component of your library with `copy`, the library's as it
    /// is now: its source and build, in the files the talk's copy has, and its entry in the
    /// talk's index, which says it was copied from `copy`. One step, named "Update <Tag>", which
    /// changes nothing of the talk's text; undone, the talk's copy is back as it was. Nothing is
    /// written until a save. Refused, with nothing changed, unless the talk has a copy of the
    /// component `copy` is, from the same library, with a source and a build to replace, and
    /// `copy`'s source is the component the talk's copy is.
    pub fn update_from_library(&mut self, copy: &LibraryCopy) -> Result<(), EditRefused> {
        self.finish_before_edit()?;
        let index = added_files::build_index(&*self.files).ok_or(EditRefused::CouldNotBeMade)?;
        let entry = index
            .components
            .into_iter()
            .find(|entry| entry.origin.as_ref().is_some_and(|origin| origin.library == copy.origin.library && origin.name == copy.origin.name))
            .ok_or(EditRefused::CouldNotBeMade)?;
        let named = std::str::from_utf8(&copy.source).ok().and_then(slides_components::component_tag);
        if named.as_deref() != Some(entry.tag.as_str()) || !slides_components::safe_stem(&entry.file) {
            return Err(EditRefused::ComponentNotLoaded);
        }
        let after = BuildEntry { source_hash: source_hash(&copy.source), origin: Some(copy.origin.clone()), ..entry.clone() };
        self.replace_component(entry, after, copy.source.clone(), copy.build.clone())
    }

    /// Replaces the talk's copy of the component `entry` is, its source and build, with `source`
    /// and `build`, and its index entry with `after`: one step, named "Update <Tag>", as
    /// [`Self::update_from_library`] says.
    pub(super) fn replace_component(&mut self, entry: BuildEntry, after: BuildEntry, source: Arc<[u8]>, build: Arc<[u8]>) -> Result<(), EditRefused> {
        let source_path = format!("components/{}.rs", entry.file);
        let build_path = format!("build/{}.wasm", entry.file);
        let before_source: Arc<[u8]> = self.files.read(&source_path).ok_or(EditRefused::CouldNotBeMade)?.into();
        let before_build: Arc<[u8]> = self.files.read(&build_path).ok_or(EditRefused::CouldNotBeMade)?.into();
        let files: Vec<FileSwap> = [
            FileSwap { path: source_path, before: before_source, after: source },
            FileSwap { path: build_path, before: before_build, after: build },
        ]
        .into_iter()
        .filter(|swap| swap.before != swap.after)
        .collect();
        if files.is_empty() && after == entry {
            return Ok(());
        }
        for file in &files {
            self.added.replace(&file.path, file.after.clone());
        }
        self.added.replace_build(after.clone());
        self.deck.files_added();
        self.components_looked_at();
        let at = self.current;
        self.history.record_files(update_label(&entry.tag), at, files, Some((entry, after)));
        self.typing_notes = None;
        Ok(())
    }
}

/// The head of component `tag` put in a line, with `attrs`: its opening tag as the format writes
/// one, of a tag with words if it takes `words`, and self-closing if it doesn't.
fn inline_head(tag: &str, attrs: &[(&str, &str)], words: bool) -> Option<slides_format::InlineHead> {
    let alone = tag_text(&NewTag { name: tag, attrs, body: None })?;
    let open = if words { format!("{}>", alone.strip_suffix(" />")?) } else { alone };
    let attrs = attrs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
    Some(slides_format::InlineHead { name: tag.to_string(), attrs, open })
}

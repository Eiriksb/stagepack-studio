//! The talk's own components, and the palette that offers them, with those of your library.

use std::collections::HashMap;
use std::rc::Rc;

use slides_engine::TalkComponents;

use super::*;
use super::clipboard::ComponentBrought;
use crate::library::{Library, LibraryCopy, LibraryEntry};

/// Your library as the window offers it to the talk's palette.
pub(crate) struct OfferedLibrary {
    root: PathBuf,
    entries: Vec<LibraryEntry>,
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
            (Some(offered), Some(library)) => offered.root == library.root() && offered.entries == entries,
            _ => false,
        };
        if same {
            return;
        }
        self.library = library.map(|library| OfferedLibrary {
            root: library.root().to_path_buf(),
            entries: entries.to_vec(),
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
        PaletteEntry { tag: tag.to_string(), label: palette::label(tag), ours: state.is_some(), state, takes_content, loading, library: false }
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

    /// Puts the component `tag` from the palette on the current slide, [`COMPONENT_SIZE`] big,
    /// as one step named "Insert component", and selects it: written with what
    /// [`palette::default_attrs`] gives, and, if it takes content, an empty body. One the
    /// palette doesn't offer, or one with no build, puts nothing there. One whose build can't
    /// be loaded is refused. Nothing is built.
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
        let attrs = palette::default_attrs(&schema, &self.deck.theme());
        let attrs: Vec<(&str, &str)> = attrs.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        let body = schema.children.then_some("");
        self.insert_sized(INSERT_COMPONENT, tag, &attrs, COMPONENT_SIZE, body)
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
}

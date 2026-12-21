use crate::{
    AnyElement, AnyEntity, AnyWeakEntity, App, Bounds, CachedViewContext, ContentMask, Context,
    Element, ElementId, Entity, EntityId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, PrepaintStateIndex, Render, RenderOnce, Style, StyleRefinement,
    TextStyle, WeakEntity,
};
use crate::{Empty, Window};
use anyhow::Result;
use collections::FxHashSet;
use refineable::Refineable;
use std::rc::Rc;
use std::{any::TypeId, fmt, ops::Range};

/// A dynamically-typed view handle that can be downcast to a specific `Entity<V>`.
///
/// This is the type-erased counterpart to [`ViewElement`]: it holds an entity plus
/// a function pointer to its render, and is itself a [`View`], so embedding it as an
/// element goes through the same [`ViewElement`] machinery as any other view.
#[derive(Clone, Debug)]
pub struct AnyView {
    entity: AnyEntity,
    render: fn(&AnyView, &mut Window, &mut App) -> AnyElement,
}

impl<V: Render> From<Entity<V>> for AnyView {
    fn from(value: Entity<V>) -> Self {
        AnyView {
            entity: value.into_any(),
            render: any_view::render::<V>,
        }
    }
}

impl AnyView {
    /// Embed this view as a cached [`ViewElement`] laid out at `style`.
    ///
    /// The rendered subtree is recycled from the previous frame unless
    /// [Context::notify] was called on the backing entity since it was rendered
    /// (or [Window::refresh] is called, which ignores caching).
    pub fn cached(self, style: StyleRefinement) -> ViewElement<AnyView> {
        ViewElement::new(self).cached(style)
    }

    /// Convert this to a weak handle.
    pub fn downgrade(&self) -> AnyWeakView {
        AnyWeakView {
            entity: self.entity.downgrade(),
            render: self.render,
        }
    }

    /// Convert this to a [Entity] of a specific type.
    /// If this handle does not contain a view of the specified type, returns itself in an `Err` variant.
    pub fn downcast<T: 'static>(self) -> Result<Entity<T>, Self> {
        match self.entity.downcast() {
            Ok(entity) => Ok(entity),
            Err(entity) => Err(Self {
                entity,
                render: self.render,
            }),
        }
    }

    /// Gets the [TypeId] of the underlying view.
    pub fn entity_type(&self) -> TypeId {
        self.entity.entity_type
    }

    /// The [`EntityId`] of this view.
    pub fn entity_id(&self) -> EntityId {
        self.entity.entity_id()
    }
}

impl PartialEq for AnyView {
    fn eq(&self, other: &Self) -> bool {
        self.entity == other.entity
    }
}

impl Eq for AnyView {}

/// `AnyView` is the type-erased [`View`]: its `render` is a function pointer rather
/// than a concrete type, but it participates in the reactive graph exactly like any
/// other view via [`ViewElement`].
impl View for AnyView {
    fn entity_id(&self) -> Option<EntityId> {
        Some(self.entity.entity_id())
    }

    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        (self.render)(&self, window, cx)
    }

    fn to_any_view(&self) -> Option<AnyView> {
        Some(self.clone())
    }
}

impl<V: 'static + Render> IntoElement for Entity<V> {
    type Element = ViewElement<Entity<V>>;

    fn into_element(self) -> Self::Element {
        ViewElement::new(self)
    }
}

impl IntoElement for AnyView {
    type Element = ViewElement<AnyView>;

    fn into_element(self) -> Self::Element {
        ViewElement::new(self)
    }
}

/// A weak, dynamically-typed view handle.
pub struct AnyWeakView {
    entity: AnyWeakEntity,
    render: fn(&AnyView, &mut Window, &mut App) -> AnyElement,
}

impl AnyWeakView {
    /// Upgrade to a strong `AnyView` handle, if the view is still alive.
    pub fn upgrade(&self) -> Option<AnyView> {
        let entity = self.entity.upgrade()?;
        Some(AnyView {
            entity,
            render: self.render,
        })
    }
}

impl<V: 'static + Render> From<WeakEntity<V>> for AnyWeakView {
    fn from(view: WeakEntity<V>) -> Self {
        AnyWeakView {
            entity: view.into(),
            render: any_view::render::<V>,
        }
    }
}

impl PartialEq for AnyWeakView {
    fn eq(&self, other: &Self) -> bool {
        self.entity == other.entity
    }
}

impl std::fmt::Debug for AnyWeakView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnyWeakView")
            .field("entity_id", &self.entity.entity_id)
            .finish_non_exhaustive()
    }
}

mod any_view {
    use crate::{AnyElement, AnyView, App, IntoElement, Render, Window};

    pub(crate) fn render<V: 'static + Render>(
        view: &AnyView,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let view = view.clone().downcast::<V>().unwrap();
        // Record the view's Render type name so the accessibility debug dump can
        // attribute nodes to the view that produced them.
        #[cfg(debug_assertions)]
        window
            .a11y
            .view_type_names
            .insert(view.entity_id(), std::any::type_name::<V>());
        view.update(cx, |view, cx| view.render(window, cx).into_any_element())
    }
}

/// A renderable that participates in GPUI's reactive graph — the unifying model
/// behind [`Render`] and [`RenderOnce`].
///
/// When `entity_id()` returns `Some`, that id becomes the view's identity: it gets
/// a unique element-id space (so internal `use_state` / `.id(..)` never collide
/// across siblings) and `cx.notify()` on that entity re-renders only this view's
/// subtree. `None` behaves like a stateless component.
///
/// You rarely implement `View` directly. `Entity<T: Render>` and any `T: RenderOnce`
/// get a blanket impl below; implement it by hand only when a component needs both
/// parent-supplied props *and* a backing entity for identity.
pub trait View: 'static + Sized {
    /// This view's identity, if it has one. A view typically holds the backing
    /// entity as a field and returns its [`EntityId`] here.
    ///
    /// The id becomes this view's [`ElementId`], so two views keyed on the same
    /// entity must not be rendered at the same position in the element tree
    /// (e.g. as siblings under the same parent): their internal element state
    /// (`use_state`, scroll offsets, etc.) would silently collide. Nesting is
    /// fine — the id is scoped by the parent path.
    fn entity_id(&self) -> Option<EntityId>;

    /// Render this view into an element tree, consuming `self`.
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement;

    /// This view as an [`AnyView`], if it's entity-backed: a cached view that
    /// can be rendered again on its own can be redrawn without its ancestors.
    fn to_any_view(&self) -> Option<AnyView> {
        None
    }
}

/// A stateless component (`RenderOnce`) is a `View` with no identity.
impl<T: RenderOnce> View for T {
    fn entity_id(&self) -> Option<EntityId> {
        None
    }

    #[inline]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        RenderOnce::render(self, window, cx)
    }
}

/// An entity that renders itself (`Render`) is a `View` keyed on its own id.
impl<T: Render> View for Entity<T> {
    fn entity_id(&self) -> Option<EntityId> {
        Some(Entity::entity_id(self))
    }

    #[inline]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.update(cx, |this, cx| {
            Render::render(this, window, cx).into_any_element()
        })
    }

    fn to_any_view(&self) -> Option<AnyView> {
        Some(self.clone().into())
    }
}

impl<T: Render> Entity<T> {
    /// Embed this entity as a cached [`ViewElement`] laid out at `style`.
    ///
    /// The rendered subtree is reused until the entity is notified (or the
    /// cached bounds / text style change). Caching requires a definite size:
    /// a cached view is laid out from `style` and is *not* measured from its
    /// contents. Use [`ViewElement::new`] (or `.child(entity)`) for the
    /// uncached case.
    #[track_caller]
    pub fn cached(self, style: StyleRefinement) -> ViewElement<Entity<T>> {
        ViewElement::new(self).cached(style)
    }
}

/// The element type for [`View`] implementations. Wraps a `View` and hooks it
/// into layout, prepaint, and paint. Constructed via [`ViewElement::new`].
#[doc(hidden)]
pub struct ViewElement<V: View> {
    view: Option<V>,
    entity_id: Option<EntityId>,
    cached_style: Option<StyleRefinement>,
    #[cfg(debug_assertions)]
    source: &'static core::panic::Location<'static>,
}

impl<V: View> ViewElement<V> {
    /// Wrap a [`View`] as an element.
    #[track_caller]
    pub fn new(view: V) -> Self {
        let entity_id = view.entity_id();
        ViewElement {
            entity_id,
            cached_style: None,
            view: Some(view),
            #[cfg(debug_assertions)]
            source: core::panic::Location::caller(),
        }
    }

    /// Enable caching of this view's rendered subtree, laid out at `style`.
    /// The composer supplies the layout style because caching skips rendering
    /// the contents to measure them.
    ///
    /// Crate-private on purpose: caching is only sound for entity-backed views,
    /// where [`Context::notify`] is the contract that busts the cache. A stateless
    /// view has no such contract, so a frozen subtree could never be invalidated.
    /// Reach this through [`Entity::cached`] or [`AnyView::cached`], which are
    /// entity-backed by construction.
    pub(crate) fn cached(mut self, style: StyleRefinement) -> Self {
        self.cached_style = Some(style);
        self
    }
}

impl<V: View> IntoElement for ViewElement<V> {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

struct ViewElementState {
    /// Where this frame's prepaint output went.
    prepaint_range: Range<PrepaintStateIndex>,
    cache_key: ViewElementCacheKey,
    accessed_entities: Rc<FxHashSet<EntityId>>,
    reads: Rc<FxHashSet<EntityId>>,
}

struct ViewElementCacheKey {
    bounds: Bounds<Pixels>,
    content_mask: ContentMask<Pixels>,
    text_style: TextStyle,
}

impl<V: View> Element for ViewElement<V> {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        self.entity_id.map(ElementId::View)
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        #[cfg(debug_assertions)]
        return Some(self.source);

        #[cfg(not(debug_assertions))]
        return None;
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        if let Some(entity_id) = self.entity_id {
            // Stateful path: create a reactive boundary.
            window.with_rendered_view(entity_id, |window| {
                let caching_disabled = window.is_inspector_picking(cx);
                match self.cached_style.as_ref() {
                    Some(style) if !caching_disabled => {
                        let mut root_style = Style::default();
                        root_style.refine(style);
                        let layout_id = window.request_layout(root_style, None, cx);
                        (layout_id, None)
                    }
                    _ => {
                        let mut element = self
                            .view
                            .take()
                            .unwrap()
                            .render(window, cx)
                            .into_any_element();
                        let layout_id = element.request_layout(window, cx);
                        (layout_id, Some(element))
                    }
                }
            })
        } else {
            // Stateless path: isolate subtree via type name (no entity identity).
            window.with_id(
                ElementId::Name(std::any::type_name::<V>().into()),
                |window| {
                    let mut element = self
                        .view
                        .take()
                        .unwrap()
                        .render(window, cx)
                        .into_any_element();
                    let layout_id = element.request_layout(window, cx);
                    (layout_id, Some(element))
                },
            )
        }
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        element: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if let Some(entity_id) = self.entity_id {
            // Stateful path.
            window.set_view_id(entity_id);
            window.with_rendered_view(entity_id, |window| {
                if let Some(mut element) = element.take() {
                    element.prepaint(window, cx);
                    return Some(element);
                }

                window.with_element_state::<ViewElementState, _>(
                    global_id.unwrap(),
                    |element_state, window| {
                        let content_mask = window.content_mask();
                        let text_style = window.text_style();

                        let node = window.next_frame.dispatch_tree.active_node_id().unwrap();
                        let any_view = self.view.as_ref().and_then(View::to_any_view);
                        let record = |window: &mut Window, state: &ViewElementState| {
                            if let Some(view) = any_view {
                                window.record_cached_view(
                                    CachedViewContext {
                                        view,
                                        global_id: global_id.unwrap().clone(),
                                        bounds,
                                        accessed: state.accessed_entities.clone(),
                                        reads: state.reads.clone(),
                                    },
                                    node,
                                    state.prepaint_range.clone(),
                                );
                            }
                        };

                        // Reuse goes by the previous frame's record of this
                        // view, which is current even when an ancestor reused
                        // it, so a cached view inside a freshly rendered one
                        // can be reused too.
                        if let Some(mut element_state) = element_state
                            && element_state.cache_key.bounds == bounds
                            && element_state.cache_key.content_mask == content_mask
                            && element_state.cache_key.text_style == text_style
                            && !window.dirty_views.contains(&entity_id)
                            && !window.has_pending_invalidation(entity_id)
                            && !window.refreshing
                            && let Some(previous) = window.previous_cached_view_prepaint(entity_id)
                        {
                            let prepaint_start = window.prepaint_index();
                            window.reuse_prepaint(previous, cx);
                            cx.entities
                                .extend_accessed(&element_state.accessed_entities);
                            let prepaint_end = window.prepaint_index();
                            element_state.prepaint_range = prepaint_start..prepaint_end;
                            record(window, &element_state);

                            return (None, element_state);
                        }

                        let prepaint_start = window.prepaint_index();
                        let view = self.view.take().unwrap();
                        let (element, accessed_entities, reads) =
                            window.render_cached_view(bounds, cx, |window, cx| {
                                view.render(window, cx).into_any_element()
                            });
                        let prepaint_end = window.prepaint_index();

                        let element_state = ViewElementState {
                            accessed_entities,
                            reads,
                            prepaint_range: prepaint_start..prepaint_end,
                            cache_key: ViewElementCacheKey {
                                bounds,
                                content_mask,
                                text_style,
                            },
                        };
                        record(window, &element_state);
                        (Some(element), element_state)
                    },
                )
            })
        } else {
            // Stateless path: just prepaint the element.
            window.with_id(
                ElementId::Name(std::any::type_name::<V>().into()),
                |window| {
                    element.as_mut().unwrap().prepaint(window, cx);
                },
            );
            Some(element.take().unwrap())
        }
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        element: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(entity_id) = self.entity_id {
            // Stateful path.
            window.with_rendered_view(entity_id, |window| {
                let caching_disabled = window.is_inspector_picking(cx);
                if self.cached_style.is_some() && !caching_disabled {
                    let paint_context = window.paint_context();
                    let paint_start = window.paint_index();
                    if let Some(element) = element {
                        element.paint(window, cx);
                    } else {
                        let (previous, previous_nodes) = window
                            .previous_cached_view_paint(entity_id)
                            .expect("a reused cached view was painted last frame");
                        window.reuse_paint(previous, previous_nodes, cx);
                    }
                    let paint_end = window.paint_index();
                    window.record_cached_view_paint(
                        entity_id,
                        paint_start..paint_end,
                        Some(paint_context),
                    );
                } else {
                    element.as_mut().unwrap().paint(window, cx);
                }
            });
        } else {
            // Stateless path: just paint the element.
            window.with_id(
                ElementId::Name(std::any::type_name::<V>().into()),
                |window| {
                    element.as_mut().unwrap().paint(window, cx);
                },
            );
        }
    }
}

/// A view that renders nothing
pub struct EmptyView;

impl Render for EmptyView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        Context, Entity, EntityId, Modifiers, StyleRefinement, TestAppContext, VisualTestContext,
        Window, anchored, deferred, div, point, prelude::*, px,
    };
    use std::{cell::Cell, rc::Rc};

    #[derive(Default)]
    struct Counts {
        root_renders: Cell<usize>,
        panel_renders: Cell<usize>,
        middle_renders: Cell<usize>,
        spinner_renders: Cell<usize>,
        before_clicks: Cell<usize>,
        after_clicks: Cell<usize>,
        spinner_clicks: Cell<usize>,
    }

    struct Spinner {
        width: f32,
        selector: &'static str,
        counts: Rc<Counts>,
    }

    impl Render for Spinner {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let counts = self.counts.clone();
            counts.spinner_renders.set(counts.spinner_renders.get() + 1);
            let selector = self.selector;
            div()
                .id("spinner")
                .bg(crate::red())
                .debug_selector(move || selector.into())
                .w(px(self.width))
                .h(px(20.))
                .on_click(move |_, _, _| counts.spinner_clicks.set(counts.spinner_clicks.get() + 1))
        }
    }

    /// A cached view between the panel and a spinner.
    struct Middle {
        spinner: Entity<Spinner>,
        counts: Rc<Counts>,
    }

    impl Render for Middle {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.counts
                .middle_renders
                .set(self.counts.middle_renders.get() + 1);
            div().size_full().child(
                self.spinner
                    .clone()
                    .cached(StyleRefinement::default().w(px(100.)).h(px(20.))),
            )
        }
    }

    struct Panel {
        spinner: Entity<Spinner>,
        middle: Option<Entity<Middle>>,
        popover: Option<Entity<Spinner>>,
        reads_spinner: bool,
        counts: Rc<Counts>,
    }

    impl Render for Panel {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let counts = self.counts.clone();
            counts.panel_renders.set(counts.panel_renders.get() + 1);
            let label_width = if self.reads_spinner {
                self.spinner.read(cx).width
            } else {
                10.
            };
            let before_counts = counts.clone();
            div()
                .flex()
                .flex_col()
                .size_full()
                .child(
                    div()
                        .id("before")
                        .debug_selector(|| "LABEL".into())
                        .w(px(label_width))
                        .h(px(20.))
                        .on_click(move |_, _, _| {
                            before_counts
                                .before_clicks
                                .set(before_counts.before_clicks.get() + 1)
                        }),
                )
                .child(
                    self.spinner
                        .clone()
                        .cached(StyleRefinement::default().w(px(100.)).h(px(20.))),
                )
                .child(
                    div()
                        .id("after")
                        .w(px(100.))
                        .h(px(20.))
                        .on_click(move |_, _, _| {
                            counts.after_clicks.set(counts.after_clicks.get() + 1)
                        }),
                )
                .children(self.middle.clone().map(|middle| {
                    middle.cached(StyleRefinement::default().w(px(100.)).h(px(20.)))
                }))
                .children(self.popover.clone().map(|popover| {
                    deferred(anchored().position(point(px(300.), px(300.))).child(
                        div()
                            .w(px(100.))
                            .h(px(20.))
                            .child(popover.cached(StyleRefinement::default().w(px(100.)).h(px(20.)))),
                    ))
                }))
        }
    }

    struct Root {
        panel: Entity<Panel>,
        counts: Rc<Counts>,
    }

    impl Render for Root {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.counts.root_renders.set(self.counts.root_renders.get() + 1);
            div().size_full().child(
                self.panel
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            )
        }
    }

    struct Fixture {
        root: Entity<Root>,
        panel: Entity<Panel>,
        spinner: Entity<Spinner>,
        counts: Rc<Counts>,
    }

    fn open<'a>(
        cx: &'a mut TestAppContext,
        configure: impl FnOnce(&mut Panel, &mut Context<Root>),
    ) -> (Fixture, &'a mut VisualTestContext) {
        let counts = Rc::new(Counts::default());
        let spinner_counts = counts.clone();
        let (root, cx) = cx.add_window_view(|_, cx| {
            let spinner = cx.new(|_| Spinner {
                width: 10.,
                selector: "SPINNER",
                counts: spinner_counts.clone(),
            });
            let mut panel = Panel {
                spinner,
                middle: None,
                popover: None,
                reads_spinner: false,
                counts: spinner_counts.clone(),
            };
            configure(&mut panel, cx);
            Root {
                panel: cx.new(|_| panel),
                counts: spinner_counts,
            }
        });
        let panel = cx.read(|cx| root.read(cx).panel.clone());
        let spinner = cx.read(|cx| panel.read(cx).spinner.clone());
        (
            Fixture {
                root,
                panel,
                spinner,
                counts,
            },
            cx,
        )
    }

    fn grow(spinner: &Entity<Spinner>, cx: &mut VisualTestContext) {
        spinner.update(cx, |spinner, cx| {
            spinner.width += 5.;
            cx.notify();
        });
        cx.run_until_parked();
    }

    fn view_path(entity: EntityId, cx: &mut VisualTestContext) -> Vec<EntityId> {
        cx.update(|window, _| {
            window
                .rendered_frame
                .dispatch_tree
                .view_path_reversed(entity)
                .collect()
        })
    }

    #[gpui::test]
    fn test_dirty_cached_view_redraws_without_its_ancestors(cx: &mut TestAppContext) {
        let (f, cx) = open(cx, |_, _| {});
        assert_eq!(f.counts.panel_renders.get(), 1);
        assert_eq!(f.counts.spinner_renders.get(), 1);

        for frame in 1..=3 {
            grow(&f.spinner, cx);
            assert_eq!(f.counts.panel_renders.get(), 1, "frame {frame}");
            assert_eq!(f.counts.spinner_renders.get(), 1 + frame, "frame {frame}");
            let width = 10. + 5. * frame as f32;
            assert_eq!(cx.debug_bounds("SPINNER").unwrap().size.width, px(width));
        }

        // The spliced subtree hangs where it did, under the panel and root.
        assert_eq!(
            view_path(f.spinner.entity_id(), cx),
            vec![
                f.spinner.entity_id(),
                f.panel.entity_id(),
                f.root.entity_id()
            ]
        );

        // Hitboxes and listeners on both sides of the splice still work.
        cx.simulate_click(point(px(5.), px(5.)), Modifiers::none());
        cx.simulate_click(point(px(5.), px(25.)), Modifiers::none());
        cx.simulate_click(point(px(5.), px(45.)), Modifiers::none());
        assert_eq!(f.counts.before_clicks.get(), 1);
        assert_eq!(f.counts.spinner_clicks.get(), 1);
        assert_eq!(f.counts.after_clicks.get(), 1);

        // The panel still renders when it's the one notified, reusing its
        // clean cached spinner.
        let panel_renders = f.counts.panel_renders.get();
        let spinner_renders = f.counts.spinner_renders.get();
        f.panel.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(f.counts.panel_renders.get(), panel_renders + 1);
        assert_eq!(f.counts.spinner_renders.get(), spinner_renders);
        grow(&f.spinner, cx);
        assert_eq!(f.counts.panel_renders.get(), panel_renders + 1);
        assert_eq!(cx.debug_bounds("SPINNER").unwrap().size.width, px(30.));

        // A spinner reused inside the re-rendered panel still takes clicks.
        f.panel.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.simulate_click(point(px(5.), px(25.)), Modifiers::none());
        assert_eq!(f.counts.spinner_clicks.get(), 2);
    }

    #[gpui::test]
    fn test_cached_root_renders_only_when_notified(cx: &mut TestAppContext) {
        let (f, cx) = open(cx, |_, _| {});
        cx.update(|window, _| window.set_root_cached(true));
        cx.run_until_parked();
        let root_renders = f.counts.root_renders.get();

        grow(&f.spinner, cx);
        grow(&f.spinner, cx);
        assert_eq!(f.counts.root_renders.get(), root_renders);
        assert_eq!(cx.debug_bounds("SPINNER").unwrap().size.width, px(20.));

        f.root.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(f.counts.root_renders.get(), root_renders + 1);
        cx.simulate_click(point(px(5.), px(45.)), Modifiers::none());
        assert_eq!(f.counts.after_clicks.get(), 1);
    }

    /// Draws a cached spinner in a transaction it rolls back, then again, as
    /// a list does when it scrolls to an autoscroll request.
    struct RolledBack {
        spinner: Entity<Spinner>,
    }

    impl IntoElement for RolledBack {
        type Element = Self;

        fn into_element(self) -> Self {
            self
        }
    }

    impl crate::Element for RolledBack {
        type RequestLayoutState = ();
        type PrepaintState = Option<crate::AnyElement>;

        fn id(&self) -> Option<crate::ElementId> {
            None
        }

        fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
            None
        }

        fn request_layout(
            &mut self,
            _: Option<&crate::GlobalElementId>,
            _: Option<&crate::InspectorElementId>,
            window: &mut Window,
            cx: &mut crate::App,
        ) -> (crate::LayoutId, ()) {
            let mut style = crate::Style::default();
            style.size.width = px(100.).into();
            style.size.height = px(20.).into();
            (window.request_layout(style, None, cx), ())
        }

        fn prepaint(
            &mut self,
            _: Option<&crate::GlobalElementId>,
            _: Option<&crate::InspectorElementId>,
            bounds: crate::Bounds<crate::Pixels>,
            _: &mut (),
            window: &mut Window,
            cx: &mut crate::App,
        ) -> Option<crate::AnyElement> {
            let draw = |window: &mut Window, cx: &mut crate::App| {
                let mut child = self
                    .spinner
                    .clone()
                    .cached(StyleRefinement::default().w(px(100.)).h(px(20.)))
                    .into_any_element();
                child.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
                child
            };
            let _ = window.transact(|window| {
                draw(window, cx);
                Err::<(), ()>(())
            });
            Some(draw(window, cx))
        }

        fn paint(
            &mut self,
            _: Option<&crate::GlobalElementId>,
            _: Option<&crate::InspectorElementId>,
            _: crate::Bounds<crate::Pixels>,
            _: &mut (),
            child: &mut Option<crate::AnyElement>,
            window: &mut Window,
            cx: &mut crate::App,
        ) {
            child.as_mut().unwrap().paint(window, cx);
        }
    }

    struct RollbackRoot {
        spinner: Entity<Spinner>,
    }

    impl Render for RollbackRoot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(RolledBack {
                spinner: self.spinner.clone(),
            })
        }
    }

    #[gpui::test]
    fn test_rolled_back_cached_view_stays_spliceable(cx: &mut TestAppContext) {
        let (root, cx) = cx.add_window_view(|_, cx| RollbackRoot {
            spinner: cx.new(|_| Spinner {
                width: 10.,
                selector: "SPINNER",
                counts: Rc::default(),
            }),
        });
        let spinner = cx.read(|cx| root.read(cx).spinner.entity_id());
        let spliceable = cx.update(|window, _| {
            window.rendered_frame.cached_views.is_spliceable(spinner)
        });
        assert!(spliceable, "the rolled-back attempt left no duplicate record");
    }

    /// A spinner in a cached view, faded by a div above them: a div's opacity
    /// applies only while painting.
    struct FadedRoot {
        middle: Entity<Middle>,
    }

    impl Render for FadedRoot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().opacity(0.5).child(
                self.middle
                    .clone()
                    .cached(StyleRefinement::default().w(px(100.)).h(px(20.))),
            )
        }
    }

    #[gpui::test]
    fn test_spliced_view_keeps_its_ancestors_opacity(cx: &mut TestAppContext) {
        let counts = Rc::new(Counts::default());
        let spinner_counts = counts.clone();
        let (root, cx) = cx.add_window_view(|_, cx| {
            let spinner = cx.new(|_| Spinner {
                width: 10.,
                selector: "SPINNER",
                counts: spinner_counts.clone(),
            });
            FadedRoot {
                middle: cx.new(|_| Middle {
                    spinner,
                    counts: spinner_counts,
                }),
            }
        });
        let spinner = cx.read(|cx| root.read(cx).middle.read(cx).spinner.clone());
        grow(&spinner, cx);
        assert_eq!(counts.middle_renders.get(), 1, "the spinner was spliced");

        let alphas = cx.update(|window, _| {
            window
                .rendered_frame
                .scene
                .quads
                .iter()
                .map(|quad| quad.background.solid.a)
                .collect::<Vec<_>>()
        });
        assert_eq!(alphas, vec![0.5]);
    }

    /// Paints its child under a top edge fade, as a scroll fade wraps a list.
    struct EdgeFadedRoot {
        middle: Entity<Middle>,
    }

    struct EdgeFaded(crate::AnyElement);

    impl IntoElement for EdgeFaded {
        type Element = Self;

        fn into_element(self) -> Self {
            self
        }
    }

    impl crate::Element for EdgeFaded {
        type RequestLayoutState = ();
        type PrepaintState = ();

        fn id(&self) -> Option<crate::ElementId> {
            None
        }

        fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
            None
        }

        fn request_layout(
            &mut self,
            _: Option<&crate::GlobalElementId>,
            _: Option<&crate::InspectorElementId>,
            window: &mut Window,
            cx: &mut crate::App,
        ) -> (crate::LayoutId, ()) {
            (self.0.request_layout(window, cx), ())
        }

        fn prepaint(
            &mut self,
            _: Option<&crate::GlobalElementId>,
            _: Option<&crate::InspectorElementId>,
            _: crate::Bounds<crate::Pixels>,
            _: &mut (),
            window: &mut Window,
            cx: &mut crate::App,
        ) {
            self.0.prepaint(window, cx);
        }

        fn paint(
            &mut self,
            _: Option<&crate::GlobalElementId>,
            _: Option<&crate::InspectorElementId>,
            bounds: crate::Bounds<crate::Pixels>,
            _: &mut (),
            _: &mut (),
            window: &mut Window,
            cx: &mut crate::App,
        ) {
            let fade = crate::EdgeFade {
                bounds,
                band: px(10.),
                band_top: None,
                band_bottom: None,
                band_left: None,
                band_right: None,
                top: true,
                bottom: false,
                left: false,
                right: false,
            };
            window.with_edge_fade(Some(fade), |window| self.0.paint(window, cx));
        }
    }

    impl Render for EdgeFadedRoot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            EdgeFaded(
                self.middle
                    .clone()
                    .cached(StyleRefinement::default().w(px(100.)).h(px(20.)))
                    .into_any_element(),
            )
        }
    }

    #[gpui::test]
    fn test_spliced_view_keeps_its_ancestors_edge_fade(cx: &mut TestAppContext) {
        let counts = Rc::new(Counts::default());
        let spinner_counts = counts.clone();
        let (root, cx) = cx.add_window_view(|window, cx| {
            // As the app does: the fade is set only while the root paints.
            window.set_root_cached(true);
            let spinner = cx.new(|_| Spinner {
                width: 10.,
                selector: "SPINNER",
                counts: spinner_counts.clone(),
            });
            EdgeFadedRoot {
                middle: cx.new(|_| Middle {
                    spinner,
                    counts: spinner_counts,
                }),
            }
        });
        let fades = |cx: &mut crate::VisualTestContext| {
            cx.update(|window, _| {
                window
                    .rendered_frame
                    .scene
                    .quads
                    .iter()
                    .map(|quad| quad.fade.band_top)
                    .collect::<Vec<_>>()
            })
        };
        let painted = fades(cx);
        assert!(painted.iter().all(|band| *band > 0.), "{painted:?}");
        let spinner = cx.read(|cx| root.read(cx).middle.read(cx).spinner.clone());
        grow(&spinner, cx);
        assert_eq!(counts.middle_renders.get(), 1, "the spinner was spliced");
        assert_eq!(fades(cx), painted);
    }

    #[gpui::test]
    fn test_request_redraw_skips_readers(cx: &mut TestAppContext) {
        let (f, cx) = open(cx, |panel, _| panel.reads_spinner = true);
        let spinner_renders = f.counts.spinner_renders.get();
        let spinner = f.spinner.entity_id();
        cx.update(|_, cx| cx.request_redraw(spinner));
        cx.run_until_parked();
        assert_eq!(f.counts.spinner_renders.get(), spinner_renders + 1);
        assert_eq!(f.counts.panel_renders.get(), 1);
    }

    #[gpui::test]
    fn test_view_reading_a_dirty_view_rerenders(cx: &mut TestAppContext) {
        let (f, cx) = open(cx, |panel, _| panel.reads_spinner = true);
        grow(&f.spinner, cx);
        assert_eq!(f.counts.panel_renders.get(), 2);
        assert_eq!(cx.debug_bounds("LABEL").unwrap().size.width, px(15.));
    }

    #[gpui::test]
    fn test_splice_through_nested_and_deferred_cached_views(cx: &mut TestAppContext) {
        let mut inner = None;
        let mut popover = None;
        let (f, cx) = open(cx, |panel, cx| {
            let counts = panel.counts.clone();
            let spinner = cx.new(|_| Spinner {
                width: 10.,
                selector: "INNER",
                counts: counts.clone(),
            });
            inner = Some(spinner.clone());
            panel.middle = Some(cx.new(|_| Middle {
                spinner,
                counts: counts.clone(),
            }));
            let spinner = cx.new(|_| Spinner {
                width: 10.,
                selector: "POPOVER",
                counts,
            });
            popover = Some(spinner.clone());
            panel.popover = Some(spinner);
        });
        let (inner, popover) = (inner.unwrap(), popover.unwrap());
        let renders = f.counts.spinner_renders.get();

        for frame in 1..=2 {
            grow(&inner, cx);
            grow(&popover, cx);
            grow(&f.spinner, cx);
            assert_eq!(f.counts.panel_renders.get(), 1);
            assert_eq!(f.counts.middle_renders.get(), 1);
            assert_eq!(f.counts.spinner_renders.get(), renders + 3 * frame);
            assert_eq!(cx.debug_bounds("SPINNER").unwrap().size.width, px(10. + 5. * frame as f32));
        }

        cx.simulate_click(point(px(5.), px(65.)), Modifiers::none());
        cx.simulate_click(point(px(305.), px(305.)), Modifiers::none());
        cx.simulate_click(point(px(5.), px(45.)), Modifiers::none());
        assert_eq!(f.counts.spinner_clicks.get(), 2);
        assert_eq!(f.counts.after_clicks.get(), 1);

        // Redrawing the middle view redraws its spinner with it. (Clicks
        // refresh the whole window, so count from here.)
        let middle = cx.read(|cx| f.panel.read(cx).middle.clone().unwrap());
        let (panel_renders, middle_renders) =
            (f.counts.panel_renders.get(), f.counts.middle_renders.get());
        middle.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(f.counts.middle_renders.get(), middle_renders + 1);
        assert_eq!(f.counts.panel_renders.get(), panel_renders);
        grow(&inner, cx);
        assert_eq!(f.counts.middle_renders.get(), middle_renders + 1);
        assert_eq!(cx.debug_bounds("INNER").unwrap().size.width, px(25.));
    }
}

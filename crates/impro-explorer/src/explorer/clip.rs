//! The tree's scrolled window hangs one row above its box: the root folder's row, which the
//! panel header shows instead, stays out of sight at the top, and every other row scrolls as
//! before. The box has its own window, which clips the overflow.
use glib::subclass::prelude::*;
use gtk::{prelude::*, subclass::prelude::*};
use std::cell::Cell;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TopClip {
        pub hidden: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TopClip {
        const NAME: &'static str = "ImproExplorerTopClip";
        type Type = super::TopClip;
        type ParentType = gtk::EventBox;
    }

    impl ObjectImpl for TopClip {}

    impl WidgetImpl for TopClip {
        fn size_allocate(&self, allocation: &gtk::Allocation) {
            // As GtkEventBox does with a visible window (its child lives in that window's
            // coordinates), except that the child starts `hidden` pixels above the top.
            let widget = self.obj();
            widget.set_allocation(allocation);
            if widget.is_realized() {
                if let Some(window) = widget.window() {
                    window.move_resize(
                        allocation.x(),
                        allocation.y(),
                        allocation.width(),
                        allocation.height(),
                    );
                }
            }
            if let Some(child) = widget.child() {
                let hidden = self.hidden.get();
                child.size_allocate(&gtk::Allocation::new(
                    0,
                    -hidden,
                    allocation.width(),
                    allocation.height() + hidden,
                ));
            }
        }
    }

    impl ContainerImpl for TopClip {}
    impl BinImpl for TopClip {}
    impl EventBoxImpl for TopClip {}
}

glib::wrapper! {
    // `pub` for the subclass machinery; the private `clip` module keeps it in the crate.
    pub struct TopClip(ObjectSubclass<imp::TopClip>)
        @extends gtk::EventBox, gtk::Bin, gtk::Container, gtk::Widget, @implements gtk::Buildable;
}

impl TopClip {
    pub(crate) fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let clip: Self = glib::Object::new();
        clip.set_visible_window(true);
        clip.set_above_child(false);
        clip.style_context().add_class("impro-explorer-clip");
        clip.add(child);
        clip
    }

    /// How many pixels at the top of the child are kept out of sight.
    pub(crate) fn set_hidden(&self, hidden: i32) {
        let hidden = hidden.max(0);
        if self.imp().hidden.replace(hidden) != hidden {
            self.queue_resize();
        }
    }
}

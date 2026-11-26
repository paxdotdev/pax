use pax_kit::*;

pax_kit::runnable! { root: crate::AccessibilityForm }

#[pax]
#[file("lib.pax")]
pub struct AccessibilityForm {
    pub display_name: Property<String>,
    pub email_updates: Property<bool>,
    pub save_count: Property<usize>,
    pub message: Property<String>,
    pub in_overlay: Property<bool>,
}

impl AccessibilityForm {
    pub fn save(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        let name = self.display_name.get();
        if name.trim().is_empty() {
            self.message
                .set("Enter a display name before saving.".into());
            return;
        }
        let count = self.save_count.get() + 1;
        self.save_count.set(count);
        let updates = if self.email_updates.get() {
            "on"
        } else {
            "off"
        };
        self.message.set(format!(
            "Saved {count}. Display name {}, email updates {updates}.",
            name.trim()
        ));
    }

    pub fn change_layer(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        if let Err(error) = self.move_checkbox(ctx) {
            self.message.set(error.to_string());
        }
    }

    fn move_checkbox(&self, ctx: &NodeContext) -> Result<(), NodeError> {
        let root = ctx.app_root()?;
        let checkbox = root.query("#email_checkbox").one()?;
        if self.in_overlay.get() {
            checkbox.move_to_home()?;
        } else {
            let destination = root.query("#overlay_row").one()?;
            checkbox.move_to_append_child(&destination)?;
        }
        self.in_overlay.set(!self.in_overlay.get());
        Ok(())
    }
}

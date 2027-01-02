use super::*;

pub(super) fn card_at(
    view: ViewMode,
    bounds: &[(D2D_RECT_F, AccountKey)],
    (x, y): (f32, f32),
) -> Option<AccountKey> {
    if view != ViewMode::Dashboard {
        return None;
    }
    bounds.iter().rev().find_map(|(r, key)| {
        (x >= r.left && x < r.right && y >= r.top && y < r.bottom).then_some(*key)
    })
}

type CardMenu = [(&'static str, Option<UiAction>); 7];

pub(super) fn card_menu(p: &ProviderSnapshot, config: &AppConfig) -> CardMenu {
    let key = p.account_key();
    let pin = if p.in_keys(&config.pinned_accounts) {
        "Unpin from Top"
    } else {
        "Pin to Top"
    };
    let can_collapse =
        config.is_snapshot_collapsed(p) || card_has_collapsible_body(p, config.compact_mode);
    let collapse = if config.is_snapshot_collapsed(p) {
        "Expand Card"
    } else {
        "Collapse Card"
    };
    [
        (pin, Some(UiAction::ToggleFavorite(key))),
        ("Copy Summary", Some(UiAction::CopyProvider(key))),
        (
            "Open Usage Dashboard",
            p.id.usage_url().map(|_| UiAction::OpenUsagePage(key)),
        ),
        (
            collapse,
            can_collapse.then_some(UiAction::ToggleCollapseCard(key)),
        ),
        ("Rename Account...", Some(UiAction::RenameAccount(key))),
        ("Hide Account", Some(UiAction::ToggleAccountVisibility(key))),
        ("Refresh Now", Some(UiAction::Refresh)),
    ]
}

pub(super) fn card_command(items: &CardMenu, command: usize) -> Option<UiAction> {
    items.get(command.checked_sub(1)?)?.1
}

pub(super) struct PopupMenu(pub(super) HMENU);

impl Drop for PopupMenu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

pub(super) unsafe fn build_card_menu(items: &CardMenu) -> windows::core::Result<PopupMenu> {
    let menu = PopupMenu(CreatePopupMenu()?);
    for (i, &(label, action)) in items.iter().enumerate() {
        if i == 5 {
            AppendMenuW(menu.0, MF_SEPARATOR, 0, PCWSTR::null())?;
        }
        let flags = if action.is_some() {
            MF_STRING
        } else {
            MF_STRING | MF_GRAYED
        };
        AppendMenuW(menu.0, flags, i + 1, &windows::core::HSTRING::from(label))?;
    }
    Ok(menu)
}

pub(super) unsafe fn track_card_menu(
    hwnd: HWND,
    lparam: LPARAM,
    items: &CardMenu,
) -> Option<UiAction> {
    let mut pt = POINT {
        x: lparam.0 as i16 as i32,
        y: (lparam.0 >> 16) as i16 as i32,
    };
    if !ClientToScreen(hwnd, &mut pt).as_bool() {
        return None;
    }
    let menu = build_card_menu(items).ok()?;
    let _ = SetForegroundWindow(hwnd);
    let command = TrackPopupMenu(
        menu.0,
        TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    );
    let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
    card_command(items, command.0 as usize)
}

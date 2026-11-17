// Added to mainMenuDlg.gui (see EXTENSIONS in lib.rs).
//
// The original game replays a recorded game (fps/recordings/demo000.rec) after 30 seconds on the main menu, and when Space is
// pressed. Those recordings are the original engine's network stream; this port does not play them back. Starting the
// "demo" hid the main menu and then failed, leaving a broken screen. Both entry points now do nothing.
function mainMenuDlg::startDemoTimer(%this)
{
}

function startDemo(%val)
{
}

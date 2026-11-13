new GuiControlProfile("ChatHudMessageProfile")
{
    fontType = "Arial";
    fontSize = "16";
    fontColor = "44 172 181";
    fontColors[1] = "4 235 105";
    fontColors[2] = "219 200 128";
    fontColors[3] = "77 253 95";
    fontColors[4] = "40 231 240";
    fontColors[5] = "200 200 50 200";
    autoSizeWidth = "1";
    autoSizeHeight = "1";
};

new GuiControlProfile("ChatHudScrollProfile")
{
    opaque = "0";
    border = "1";
    borderColor = "0 255 0";
    bitmap = "common/ui/darkScroll";
    hasBitmapArray = "1";
};

new GuiControlProfile("HudScrollProfile")
{
    border = "0";
    opaque = "0";
    bitmap = "common/ui/darkScroll";
    hasBitmapArray = "1";
};

new GuiControlProfile("HudTextProfile")
{
    border = "0";
    opaque = "0";
    fontColor = "200 200 200";
};

new GuiControlProfile("HudEditProfile")
{
    opaque = "1";
    fillColor = "0 0 0 50";
    fillColorHL = "0 0 0 50";
    border = "1";
    borderColor = "0 0 100";
    fontColor = "255 255 255";
    fontColorHL = "255 255 255";
    fontColorNA = "255 255 255";
    textOffset = "0 2";
    autoSizeWidth = "0";
    autoSizeHeight = "1";
    tab = "1";
    canKeyFocus = "1";
};

new GuiControlProfile("CenterPrintProfile")
{
    opaque = "0";
    border = "0";
};

new GuiControlProfile("CenterPrintTextProfile")
{
    opaque = "0";
    fontType = "Arial";
    fontSize = "22";
    fontColor = "255 255 0";
};

new GuiControlProfile("CurrentZoneTextProfile")
{
    opaque = "0";
    fontType = "Arial";
    fontSize = "22";
    fontColor = "255 255 255";
};

new GuiControlProfile("PlayerNameTextProfile")
{
    opaque = "0";
    fontType = "Arial";
    fontSize = "22";
    fontColor = "200 200 200";
};

new GuiControlProfile("ShotProgressProfile")
{
    opaque = "0";
    fillColor = "255 255 0 100";
    border = "1";
    borderColor = "255 255 255 255";
};

new GuiControlProfile(scoreBoardHudProfile)
{
    bitmap = "./orbz/skins/hudWindow.png";
    hasBitmapArray = "1";
    fillColor = "0 0 0 0";
};

new GuiControlProfile(scoreBoardPlaceTextProfile)
{
    fontType = "Arial Rounded MT Bold";
    fontSize = "10";
    fontColor = "255 255 255 255";
    justify = "center";
};

new GuiControlProfile(scoreBoardTextProfile)
{
    fontType = "Arial";
    fontSize = "14";
    fontColor = "255 255 255 255";
};

new GuiControlProfile(scoreBoardPlayerNameProfile) : scoreBoardTextProfile
{
    fontColor = "255 255 255 255";
};

new GuiControlProfile(scoreBoardLocalPlayerNameProfile) : scoreBoardTextProfile
{
    fontColor = "255 255 0 255";
};

new GuiControlProfile(scoreBoardScoreProfile) : scoreBoardTextProfile
{
    justify = "right";
};

new GuiControlProfile(scoreBoardLocalScoreProfile) : scoreBoardTextProfile
{
    fontColor = "255 255 0 255";
    justify = "right";
};

new GuiControlProfile(scoreBoardCurrentRoundProfile) : scoreBoardTextProfile
{
    fontColor = "0 255 0 255";
    justify = "right";
};

new GuiControlProfile(hudWindowProfile)
{
    bitmap = "./orbz/skins/hudWindow.png";
    hasBitmapArray = "1";
    fillColor = "0 0 0 0";
};

new GuiControlProfile(scoreHudProfile)
{
    bitmap = "./orbz/scoreFont.png";
    hasBitmapArray = "1";
};

new GuiControlProfile(powerBarHudProfile)
{
    bitmap = "./orbz/powerBar.png";
    hasBitmapArray = "1";
    frameRate = "25";
};

new GuiControlProfile(powerupHudProfile)
{
    bitmap = "./orbz/powerupWindow.png";
    hasBitmapArray = "1";
    frameRate = "20";
};

new GuiControlProfile(messagesHudProfile)
{
    fontType = "Arial Rounded MT Bold";
    fontSize = "24";
    fontColor = "230 230 0";
    justify = "center";
    autoSizeHeight = "1";
    autoSizeWidth = "0";
    shadow = "1";
};

new GuiControlProfile("chatInputHudProfile")
{
    fontType = "Arial Rounded MT Bold";
    fontSize = "16";
    fontColor = "0 255 0 255";
    opaque = "0";
    border = "0";
    fontColor = "255 255 255";
    textOffset = "0 2";
    autoSizeWidth = "0";
    autoSizeHeight = "0";
    tab = "1";
    canKeyFocus = "1";
};

new GuiControlProfile(lagHudProfile)
{
    bitmap = "./orbz/lagHud.png";
    hasBitmapArray = "1";
    frameRate = "20";
};

new GuiControlProfile(orbzWindowProfile)
{
    opaque = "0";
    border = "0";
    bitmap = "./orbz/skins/window.png";
    hasBitmapArray = "1";
};

new GuiControlProfile(orbzTitleWindowProfile)
{
    opaque = "0";
    border = "0";
    fontType = "Arial Rounded MT Bold";
    fontSize = "22";
    fontColor = "255 255 0";
    bitmap = "./orbz/skins/titleWindow.png";
    textOffset = "0 7";
    hasBitmapArray = "1";
    justify = "center";
};

new GuiControlProfile(orbzButtonWindowProfile) : orbzTitleWindowProfile
{
    bitmap = "./orbz/skins/buttonWindow.png";
};

new GuiControlProfile(orbzButtonWindowSolidProfile) : orbzTitleWindowProfile
{
    bitmap = "./orbz/skins/buttonWindowSolid.png";
};

new GuiControlProfile(orbzTextProfile)
{
    fontType = "Arial Rounded MT Bold";
    fontSize = "22";
    fontColor = "255 255 255";
    autoSizeWidth = "1";
    autoSizeHeight = "1";
};

new GuiControlProfile(orbzSmallerTextProfile) : orbzTextProfile
{
    fontSize = "18";
};

new GuiControlProfile(orbzLargerTextProfile) : orbzTextProfile
{
    fontSize = "26";
};

new GuiControlProfile(orbzLargestTextProfile) : orbzTextProfile
{
    fontSize = "32";
    fontColor = "255 255 0";
};

new GuiControlProfile(orbzCenteredTextProfile) : orbzTextProfile
{
    autoSizeWidth = "0";
    justify = "center";
};

new GuiControlProfile(orbzSmallerCenteredTextProfile) : orbzSmallerTextProfile
{
    autoSizeWidth = "0";
    justify = "center";
};

new GuiControlProfile(orbzLargerCenteredTextProfile) : orbzLargerTextProfile
{
    autoSizeWidth = "0";
    justify = "center";
};

new GuiControlProfile(orbzLargestCenteredTextProfile) : orbzLargestTextProfile
{
    autoSizeWidth = "0";
    justify = "center";
};

new GuiControlProfile(orbzLobbyMessageProfile) : orbzCenteredTextProfile
{
    shadow = "1";
};

new GuiControlProfile(orbzTutorialMessageProfile) : orbzLargerCenteredTextProfile
{
    shadow = "1";
};

new GuiControlProfile(orbzTutorialMessage2Profile) : orbzCenteredTextProfile
{
    shadow = "1";
};

new GuiControlProfile(orbzLeaderNameProfile) : orbzTextProfile
{
    fontSize = "38";
    fontColor = "255 255 255";
    justify = "center";
    autoSizeWidth = "0";
    shadow = "1";
};

new GuiControlProfile(orbzLeaderStatusProfile) : orbzTextProfile
{
    fontSize = "22";
    fontColor = "200 200 255";
    justify = "center";
    autoSizeWidth = "0";
    shadow = "1";
};

new GuiControlProfile(orbzHighScoreProfile) : orbzTextProfile
{
    fontSize = "26";
    fontColor = "255 255 0";
    justify = "center";
    autoSizeWidth = "0";
    shadow = "1";
};

new GuiControlProfile(orbzControlProfile)
{
    bitmap = "./orbz/skins/control.png";
    fillColor = "0 0 128";
    hasBitmapArray = "1";
};

new GuiControlProfile(orbzTextEditProfile)
{
    opaque = "0";
    border = "0";
    fontType = "Arial Rounded MT Bold";
    fontSize = "20";
    fontColor = "255 255 255";
    fontColorHL = "109 109 250";
    fontColorNA = "8 0 179";
    cursorColor = "255 255 255";
    textOffset = "0 1";
    autoSizeWidth = "0";
    autoSizeHeight = "0";
    tab = "1";
    canKeyFocus = "1";
};

new GuiControlProfile(orbzScrollProfile)
{
    opaque = "0";
    borderThickness = "0";
    bitmap = "./orbz/skins/scrollBar.png";
    hasBitmapArray = "1";
};

new GuiControlProfile(orbzTextArrayProfile) : orbzTextProfile
{
    fontSize = "22";
    fontColorHL = "255 255 0";
    fillColorHL = "109 109 255 64";
};

new GuiControlProfile(orbzSmallerTextArrayProfile) : orbzTextArrayProfile
{
    fontSize = "18";
};

new GuiControlProfile(orbzCheckBoxProfile)
{
    fontType = "Arial Rounded MT Bold";
    fontSize = "22";
    fontColor = "255 255 255";
    fontColorHL = "255 255 255";
    opaque = "0";
    border = "0";
    fixedExtent = "1";
    justify = "left";
    bitmap = "./orbz/skins/checkBox.png";
    hasBitmapArray = "1";
};

new GuiControlProfile(orbzLobbyChatProfile)
{
    fontType = "Arial Rounded MT Bold";
    fontSize = "16";
    fontColor = "255 255 255";
    fontColors[1] = "100 100 100";
    fontColors[2] = "0 0 0";
    fontColors[3] = "0 0 0";
    fontColors[4] = "0 0 0";
    fontColors[5] = "0 0 0";
    autoSizeWidth = "1";
    autoSizeHeight = "1";
};

new GuiControlProfile(orbzContentProfile)
{
    opaque = "1";
    fillColor = "0 0 0";
};

new GuiControlProfile("orbzProgressProfile")
{
    opaque = "0";
    border = "0";
    fillColor = "109 109 255 200";
};

new GuiControlProfile(soloButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/solo.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(onlineButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/online.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(optionsButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/options.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(helpButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/help.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(quitButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/quit.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(quickButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/quick.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(searchButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/search.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(hostButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/host.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(menuButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/menu.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(startButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/start.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(lobbyButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/lobby.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(mainButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/main.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(ranksButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/ranks.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(directButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/direct.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(creditsButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/credits.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(observeButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/observe.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(audioButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/audio.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(videoButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/video.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(controlsButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/controls.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(gameButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/game.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(qualityButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/quality.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(emailButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/email.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(passwordButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/password.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(highButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/high.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(lowButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/low.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(mediumButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/medium.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(customButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/custom.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(windowButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/windowButton.png";
    frameRate = "40";
    justify = "center";
    fontType = "Arial Rounded MT Bold";
    fontSize = "22";
    fontColor = "255 255 255";
    fontColorHL = "255 255 0";
    textOffset = "0 -2";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(optionButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/optionButton.png";
    frameRate = "40";
    justify = "center";
    fontType = "Arial Rounded MT Bold";
    fontSize = "22";
    fontColor = "255 255 255";
    fontColorHL = "255 255 0";
    textOffset = "0 -2";
    soundButtonDown = "optionButtonDownAudioProfile";
};

new GuiControlProfile(orbzLeftArrowButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/leftArrow.png";
    frameRate = "30";
    soundButtonDown = "optionButtonDownAudioProfile";
};

new GuiControlProfile(orbzRightArrowButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/rightArrow.png";
    frameRate = "30";
    soundButtonDown = "optionButtonDownAudioProfile";
};

new GuiControlProfile(orbzSmallLeftArrowButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/smallLeftArrow.png";
    frameRate = "30";
    soundButtonDown = "optionButtonDownAudioProfile";
};

new GuiControlProfile(orbzSmallRightArrowButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/smallRightArrow.png";
    frameRate = "30";
    soundButtonDown = "optionButtonDownAudioProfile";
};

new GuiControlProfile(BotzButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/botz.png";
    frameRate = "30";
    soundButtonDown = "optionButtonDownAudioProfile";
};

new GuiControlProfile(AddButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/add.png";
    frameRate = "30";
    soundButtonDown = "optionButtonDownAudioProfile";
};

new GuiControlProfile(RemoveButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/remove.png";
    frameRate = "30";
    soundButtonDown = "optionButtonDownAudioProfile";
};

new GuiControlProfile(buyNowButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/buynow.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile(exitGameButtonProfile)
{
    hasBitmapArray = "1";
    bitmap = "./orbz/buttons/exitGame.png";
    frameRate = "40";
    text = "";
    soundButtonDown = "buttonDownAudioProfile";
};

new GuiControlProfile("orbzHelpBackgroundProfile")
{
    opaque = "1";
    fillColor = "0 0 0 128";
};

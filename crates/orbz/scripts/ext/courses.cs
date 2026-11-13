// courses.cs -- orbz-rs addition, appended to fps/client/ui/soloDlg.gui when the game loads it.
//
// A "Courses" button in the Solo menu opens a course browser: every installed course (the official ones and any from a
// course pack), played as a one-round, no-bots, no-time-limit solo round. Each course has two high score lists:
//  * "My best": kept in ~/client/courseScores.cs, per course digest;
//  * the online board on the master server, for the same digest. The digest (getCourseHash) covers the mission file, its
//    terrain, interiors, shapes and own script, so a modified course has an empty board of its own, and the server only
//    accepts scores for courses it has verified (see server/README.md, "Course high scores").

if (isFile("~/client/courseScores.cs"))
{
    exec("~/client/courseScores.cs");
}

// ---------------------------------------------------------------- server request
function rankServer::postCourseScore(%this, %hash, %name, %player, %score, %callback)
{
    %query = "cscore^" @ %hash @ "^" @ %name @ "^" @ %player @ "^" @ %score;
    %this.startRequest(%query, %callback);
}

// ---------------------------------------------------------------- the browser
new GuiControl(courseDlg)
{
    profile = "GuiModelessDialogProfile";
    hAlign = "width";
    vAlign = "height";
    new GuiWindowCtrl(courseWindow)
    {
        profile = "orbzButtonWindowProfile";
        hAlign = "center";
        vAlign = "center";
        extent = "620 474";
        text = "Courses";
        canMove = "1";
        new GuiTextCtrl(courseTitle)
        {
            profile = "orbzLeaderNameProfile";
            hAlign = "width";
            position = "0 40";
            text = "Course";
        };
        new GuiTextCtrl(courseSubtitle)
        {
            profile = "orbzHighScoreProfile";
            hAlign = "width";
            position = "0 84";
            text = "";
        };
        new GuiAnimatedButtonCtrl()
        {
            profile = "orbzLeftArrowButtonProfile";
            position = "0 44";
            hAlign = "center";
            hAlignPadding = "-200";
            command = "courseDlg.step(-1);";
        };
        new GuiAnimatedButtonCtrl()
        {
            profile = "orbzRightArrowButtonProfile";
            position = "0 44";
            hAlign = "center";
            hAlignPadding = "200";
            command = "courseDlg.step(1);";
        };
        new GuiWindowCtrl()
        {
            profile = "orbzControlProfile";
            position = "30 130";
            extent = "270 234";
            new GuiTextCtrl(courseListName)
            {
                profile = "orbzCenteredTextProfile";
                hAlign = "width";
                position = "0 7";
            };
            new GuiBitmapCtrl(courseListImage)
            {
                profile = "GuiDefaultProfile";
                position = "10 10";
                extent = "250 188";
                vAlign = "bottom";
                vAlignPadding = "10";
            };
        };
        new GuiWindowCtrl()
        {
            profile = "orbzControlProfile";
            position = "320 130";
            extent = "270 234";
            new GuiMLTextCtrl(courseScoreText)
            {
                profile = "orbzTextProfile";
                hAlign = "width";
                hAlignPadding = "30";
                position = "10 10";
                lineSpacing = "2";
                allowColorChars = "0";
                maxChars = "-1";
                lineCount = "0";
            };
        };
        new GuiTextCtrl(courseHint)
        {
            profile = "orbzSmallerCenteredTextProfile";
            hAlign = "width";
            vAlign = "bottom";
            vAlignPadding = "80";
            text = "One round, no opponents, no time limit. Score as many points as you can.";
        };
        new GuiAnimatedButtonCtrl()
        {
            position = "30 0";
            vAlign = "bottom";
            vAlignPadding = "9";
            profile = "windowButtonProfile";
            command = "courseDlg.onBack();";
            text = "Close";
            accelerator = "escape";
        };
        new GuiAnimatedButtonCtrl()
        {
            hAlign = "center";
            vAlign = "bottom";
            vAlignPadding = "9";
            profile = "windowButtonProfile";
            command = "courseDlg.onOrb();";
            text = "Orb";
        };
        new GuiAnimatedButtonCtrl()
        {
            hAlign = "right";
            hAlignPadding = "30";
            vAlign = "bottom";
            vAlignPadding = "9";
            profile = "windowButtonProfile";
            command = "courseDlg.onStart();";
            text = "Start";
            accelerator = "return";
        };
    };
};

// course indices sorted by their sort index (courseList.cs keeps them in file order)
function courseDlg::buildOrder(%this)
{
    %n = $Client::nbrCourses;
    for (%i = 0; %i < %n; %i++)
    {
        %this.order[%i] = %i;
    }
    for (%i = 1; %i < %n; %i++)
    {
        %v = %this.order[%i];
        %key = $Client::course[%v].sortIndex;
        %j = %i - 1;
        while (%j >= 0 && $Client::course[%this.order[%j]].sortIndex > %key)
        {
            %this.order[%j + 1] = %this.order[%j];
            %j--;
        }
        %this.order[%j + 1] = %v;
    }
    %this.count = %n;
}

function courseDlg::hashOf(%this, %course)
{
    if ($Client::course[%course].hash $= "")
    {
        $Client::course[%course].hash = getCourseHash($Client::course[%course].fileName);
        $Client::course[%course].hashMissing = getCourseHashMissing($Client::course[%course].fileName);
    }
    return $Client::course[%course].hash;
}

function courseDlg::show(%this)
{
    %this.buildOrder();
    if (%this.count == 0)
    {
        return;
    }
    if (%this.pos $= "" || %this.pos >= %this.count)
    {
        %this.pos = 0;
    }
    Canvas.pushDialog(%this);
    courseWindow.setAlpha(0);
    courseWindow.animateAlpha(1, 1, $pref::Interface::dialogFadeTime);
    %this.showCourse();
}

function courseDlg::hide(%this)
{
    rankServer.cancelRequest();
    cancel(%this.fetchSchedule);
    courseWindow.setAlpha(1);
    courseWindow.animateAlpha(0, 0, $pref::Interface::dialogFadeTime);
    Canvas.schedule($pref::Interface::fadeTime, popDialog, %this);
}

function courseDlg::step(%this, %d)
{
    %this.pos = (%this.pos + %d + %this.count) % %this.count;
    %this.showCourse();
}

function courseDlg::current(%this)
{
    return %this.order[%this.pos];
}

function courseDlg::showCourse(%this)
{
    %c = %this.current();
    %hash = %this.hashOf(%c);
    courseTitle.setText($Client::course[%c].name);
    courseListName.setText("");
    courseSubtitle.setText(%this.pos + 1 @ " of " @ %this.count);
    courseListImage.setBitmap($Client::course[%c].image);
    %this.online = "";
    %this.showScores();
    cancel(%this.fetchSchedule);
    rankServer.cancelRequest();
    if (%hash !$= "" && $rankServerId > 0 && $Client::course[%c].hashMissing $= "")
    {
        %this.fetchSchedule = %this.schedule(250, fetch, %c);
    }
}

function courseDlg::fetch(%this, %c)
{
    rankServer.postCourseScore(%this.hashOf(%c), $Client::course[%c].name, 0, "", "courseDlg.onOnlineScores(" @ %c @ ");");
}

function courseDlg::onOnlineScores(%this, %c)
{
    if (%c != %this.current())
    {
        return;
    }
    %ret = rankServer.retValue;
    if (getSection(%ret, 0, "^") != 1)
    {
        %this.online = "unavailable";
    }
    else
    {
        %this.online = %ret;
    }
    %this.showScores();
}

function courseDlg::showScores(%this)
{
    %c = %this.current();
    %hash = %this.hashOf(%c);
    %t = "<just:center><font:Arial Rounded MT Bold:22>My Best\n<font:Arial Rounded MT Bold:8>\n";
    %best = $courseScore::best[%hash];
    if (%best $= "" || %best == 0)
    {
        %t = %t @ "<font:Arial Rounded MT Bold:18>none yet\n";
    }
    else
    {
        %t = %t @ "<font:Arial Rounded MT Bold:18>" @ %best @ " points\n";
    }
    %t = %t @ "<font:Arial Rounded MT Bold:8>\n<font:Arial Rounded MT Bold:22>Online Top 10\n<font:Arial Rounded MT Bold:8>\n";
    %t = %t @ "<font:Arial Rounded MT Bold:16>";
    if ($Client::course[%c].hashMissing !$= "")
    {
        %t = %t @ "Some of this course's files are\nnot installed, so it has no board.\n";
    }
    else if ($rankServerId <= 0)
    {
        %t = %t @ "Log in with online ranking\nenabled to see and post scores.\n";
    }
    else if (%this.online $= "")
    {
        %t = %t @ "loading...\n";
    }
    else if (%this.online $= "unavailable")
    {
        %t = %t @ "the server could not be reached\n";
    }
    else if (getSection(%this.online, 1, "^") != 1)
    {
        %t = %t @ "This course is not on the server's\nlist of verified courses, or it has\nbeen modified. Your scores are kept\non this computer only.\n";
    }
    else
    {
        %n = getSection(%this.online, 3, "^");
        if (%n == 0)
        {
            %t = %t @ "no scores yet - be the first!\n";
        }
                for (%i = 0; %i < %n; %i++)
        {
            %score = getSection(%this.online, 4 + %i * 2, "^");
            %name = getSection(%this.online, 5 + %i * 2, "^");
            if ($pref::Game::parentalFilter && $pref::Player::Name !$= %name)
            {
                %name = "#" @ %i + 1;
            }
            %t = %t @ %i + 1 @ ".  " @ %name @ "  -  " @ %score @ "\n";
        }
    }
    courseScoreText.setText(%t);
}

function courseDlg::onBack(%this)
{
    %this.hide();
    soloDlg.schedule(150, show);
}

function courseDlg::onOrb(%this)
{
    %this.hide();
    soloOrbDlg.schedule(150, show);
}

function courseDlg::onStart(%this)
{
    %this.schedule(100, hide);
    mainMenuGui.hide();
    mainMenuGui.startingDlg = %this;
    %this.schedule($pref::Interface::fadeTime + 100, onStart2);
}

function courseDlg::onStart2(%this)
{
    %c = %this.current();
    %hash = %this.hashOf(%c);
    $Client::challenge = -2;
    $Client::challengeCourse = $Client::course[%c].sortIndex;
    $Client::challengeDesc = "Hit every target you can.";
    $Client::challengeTip = "";
    $Client::challengeBronze = 0;
    $Client::challengeSilver = 0;
    $Client::challengeGold = 0;
    $Client::challengeHighScore = $courseScore::best[%hash];
    if ($Client::challengeHighScore $= "")
    {
        $Client::challengeHighScore = 0;
    }
    $Client::challengeRounds = 1;
    $Client::challengeBots = 0;
    $Client::challengeBotDifficulty = 0;
    $Client::challengeTimeLimit = 0;
    $Client::challengeCourseFileName = $Client::course[%c].fileName;
    $Client::challengeCourseImage = $Client::course[%c].image;
    $Client::customCourseName = $Client::course[%c].name;
    createServer("SinglePlayer");
    localConnect($pref::Player::Name);
    commandToClient(ClientGroup.getObject(0), 'startChallenge', $Client::challenge, $Client::challengeDesc, $Client::challengeTip, $Client::challengeHighScore, 0, 0, 0);
    $Game::orbIndex = $pref::Player::orb;
    $Game::tutorialMode = 0;
    $Game::customCourse = 1;
    $Game::customCourseHash = %hash;
    $Game::customCourseName = $Client::course[%c].name;
    startMatch($Client::challengeCourseFileName, 1, $Client::challengeCourseImage, 0, 0, 1);
}

// ---------------------------------------------------------------- the Solo menu's button
function courseDlg::addSoloButton(%this)
{
    // Close | Orb | Courses | Start along the bottom of the window
    %kids = soloWindow.getCount();
    for (%i = 0; %i < %kids; %i++)
    {
        %o = soloWindow.getObject(%i);
        if (%o.command $= "soloDlg.onOrb();")
        {
            %o.hAlign = "left";
            %o.hAlignPadding = 0;
            %o.position = "170 0";
        }
    }
    %b = new GuiAnimatedButtonCtrl()
    {
        hAlign = "left";
        position = "310 0";
        vAlign = "bottom";
        vAlignPadding = "9";
        profile = "windowButtonProfile";
        command = "soloDlg.onCourses();";
        text = "Courses";
    };
    soloWindow.add(%b);
}

function soloDlg::onCourses(%this)
{
    %this.hide();
    courseDlg.schedule(150, show);
}

courseDlg.addSoloButton();

// ---------------------------------------------------------------- playing a course: results and wording
package CustomCourse
{
    // a normal solo challenge never counts as a custom course
    function soloDlg::onStart2(%this)
    {
        $Game::customCourse = 0;
        Parent::onStart2(%this);
    }

    function recordChallenge()
    {
        if (!$Game::customCourse)
        {
            Parent::recordChallenge();
            return;
        }
        %player = "";
        for (%i = 0; %i < ClientGroup.getCount(); %i++)
        {
            %client = ClientGroup.getObject(%i);
            if (!%client.isAIControlled())
            {
                %player = %client;
            }
        }
        if (%player $= "")
        {
            return;
        }
        %score = %player.score;
        %hash = $Game::customCourseHash;
        %new = 0;
        if (%score > $courseScore::best[%hash])
        {
            %new = 1;
            $courseScore::best[%hash] = %score;
            export("$courseScore::*", "~/client/courseScores.cs", 0);
        }
        if (%new)
        {
            %msg = %score @ " points";
        }
        else
        {
            %msg = %score @ " points (best: " @ $courseScore::best[%hash] @ ")";
        }
        commandToClient(%player, 'recordChallenge', -2, 0, %new, "", %msg);
        if ($rankServerId > 0 && %hash !$= "" && %score > 0)
        {
            rankServer.postCourseScore(%hash, $Game::customCourseName, $rankServerId, %score, "");
        }
    }

    function clientLoadingCourse(%a, %b, %courseImage, %round, %spectator, %singlePlayer, %tutorialMode)
    {
        Parent::clientLoadingCourse(%a, %b, %courseImage, %round, %spectator, %singlePlayer, %tutorialMode);
        if (%singlePlayer && $Client::challenge == -2)
        {
            loadingGui.startMessage = "Starting " @ $Client::customCourseName @ "...";
        }
    }

    function gameTipsHud::showStartMatch(%this)
    {
        Parent::showStartMatch(%this);
        if ($Client::singlePlayer && $Client::challenge == -2)
        {
            %text = "<just:center><font:Arial Rounded MT Bold:22>" @ $Client::customCourseName @ "<font:Arial Rounded MT Bold:16>\n";
            %text = %text @ $Client::challengeDesc @ "\n";
            %text = %text @ "\n<font:Arial Rounded MT Bold:22>My Best<font:Arial Rounded MT Bold:16>\n";
            if ($Client::challengeHighScore > 0)
            {
                %text = %text @ $Client::challengeHighScore @ " points\n";
            }
            else
            {
                %text = %text @ "None\n";
            }
            gameTipsText.setText(%text);
            gameTipsText.forceReflow();
        }
    }

    function playGui::matchOver(%this)
    {
        Parent::matchOver(%this);
        if ($Client::singlePlayer && $Client::challenge == -2)
        {
            nextRoundWindow.setText($Client::customCourseName);
            nextRoundDlgLeaderName.setText("Course Complete");
            nextRoundDlgLeaderStatus.setText($Challenge::message);
            if ($Challenge::newHighScore)
            {
                nextRoundDlgSubText.setText("New personal best!");
            }
            else
            {
                nextRoundDlgSubText.setText("Returning to Main Menu");
            }
        }
    }
};
activatePackage(CustomCourse);

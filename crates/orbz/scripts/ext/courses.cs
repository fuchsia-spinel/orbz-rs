// courses.cs -- orbz-rs addition, appended to fps/client/ui/soloDlg.gui when the game loads it.
//
// A "Courses" button in the Solo menu opens a course browser: every installed course (the official ones and any from a
// course pack), played as a one-round, no-bots solo round with no time limit. A round ends when every target is hit. Time
// matters in two ways (Courses only, Challenges and Online games are untouched):
//  * every award (target points and the streak, distance and multi-hit bonuses) starts at $Course::startMultiplier times its
//    usual value and ticks down to $Course::endMultiplier over $Course::decaySeconds, see "the score clock" below;
//  * the time a finished round took is recorded, locally and on the master server, as a second list.
// Each course therefore has these lists:
//  * "My best": score and time, kept in ~/client/courseScores.cs, per course digest;
//  * the online boards (Scores and Times) on the master server, for the same digest. The digest (getCourseHash) covers the
//    mission file, its terrain, interiors, shapes and own script, so a modified course has empty boards of its own, and the
//    server only accepts scores for courses it has verified (see server/README.md, "Course high scores").

if (isFile("~/client/courseScores.cs"))
{
    exec("~/client/courseScores.cs");
}

// ---------------------------------------------------------------- the score clock (Courses only)
// Awards are worth $Course::startMultiplier times their usual value at the start of the round and fall in a straight line to
// $Course::endMultiplier at $Course::decaySeconds, where they stay. 1.0 is the value a Challenge pays. The decay is slow on
// purpose: modded courses can be big, so five minutes pass before the bonus is gone. These three numbers are the only tuning.
$Course::startMultiplier = 2.0;
$Course::endMultiplier = 1.0;
$Course::decaySeconds = 300;

function courseScoreFactor()
{
    %t = $Sim::Time - $Game::startTime;
    if ($Game::startTime <= 0 || %t <= 0)
    {
        return $Course::startMultiplier;
    }
    if (%t >= $Course::decaySeconds)
    {
        return $Course::endMultiplier;
    }
    return $Course::startMultiplier + ($Course::endMultiplier - $Course::startMultiplier) * (%t / $Course::decaySeconds);
}

// 83450 -> "1:23.4"
function courseClock(%ms)
{
    %tenths = mFloor(%ms / 100);
    %secs = mFloor(%tenths / 10);
    %m = mFloor(%secs / 60);
    %s = %secs % 60;
    if (%s < 10)
    {
        %s = "0" @ %s;
    }
    return %m @ ":" @ %s @ "." @ (%tenths % 10);
}

// true while a Courses round is what is being played (never in Challenges or Online games)
function isCourseRound()
{
    return $Game::customCourse && $Client::singlePlayer && $Client::challenge == -2;
}

// ---------------------------------------------------------------- server request
function rankServer::postCourseScore(%this, %hash, %name, %player, %score, %callback, %ms)
{
    %query = "cscore^" @ %hash @ "^" @ %name @ "^" @ %player @ "^" @ %score;
    if (%ms !$= "")
    {
        %query = %query @ "^" @ %ms;                     // the time of a finished round, in milliseconds
    }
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
        extent = "620 516";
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
            text = "No opponents. Hit every target - early hits score more.";
        };
        new GuiAnimatedButtonCtrl(courseViewButton)
        {
            position = "390 374";
            profile = "windowButtonProfile";
            command = "courseDlg.toggleView();";
            text = "Times";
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

function courseDlg::toggleView(%this)
{
    %this.view = %this.view $= "times" ? "scores" : "times";
    courseViewButton.setText(%this.view $= "times" ? "Scores" : "Times");
    %this.showScores();
}

function courseDlg::showScores(%this)
{
    %c = %this.current();
    %hash = %this.hashOf(%c);
    %times = %this.view $= "times";
    %t = "<just:center><font:Arial Rounded MT Bold:22>My Best\n<font:Arial Rounded MT Bold:8>\n";
    if (%times)
    {
        %best = $courseScore::bestTime[%hash];
        %none = %best $= "" || %best <= 0;
        %mine = courseClock(%best);
    }
    else
    {
        %best = $courseScore::best[%hash];
        %none = %best $= "" || %best == 0;
        %mine = %best @ " points";
    }
    %t = %t @ "<font:Arial Rounded MT Bold:18>" @ (%none ? "none yet" : %mine) @ "\n";
    %t = %t @ "<font:Arial Rounded MT Bold:8>\n<font:Arial Rounded MT Bold:22>Online " @ (%times ? "Fastest 10" : "Top 10") @ "\n<font:Arial Rounded MT Bold:8>\n";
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
        // 1^verified^yourBest^n^(score^name)*n^yourBestMs^m^(ms^name)*m
        %n = getSection(%this.online, 3, "^");
        if (%times)
        {
            %first = 6 + %n * 2;
            %n = getSection(%this.online, 5 + %n * 2, "^");
            if (%n $= "")
            {
                %n = 0;
            }
        }
        else
        {
            %first = 4;
        }
        if (%n == 0)
        {
            %t = %t @ (%times ? "no times yet - be the first!\n" : "no scores yet - be the first!\n");
        }
        for (%i = 0; %i < %n; %i++)
        {
            %v = getSection(%this.online, %first + %i * 2, "^");
            %name = getSection(%this.online, %first + 1 + %i * 2, "^");
            if ($pref::Game::parentalFilter && $pref::Player::Name !$= %name)
            {
                %name = "#" @ %i + 1;
            }
            %t = %t @ %i + 1 @ ".  " @ %name @ "  -  " @ (%times ? courseClock(%v) : %v) @ "\n";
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
    soloOrbDlg.returnTo = courseDlg;                  // back to this menu afterwards, not to the Challenges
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
    $Client::challengeDesc = "Hit every target.\nEarly hits score more.";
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

    // picking an orb from the Courses menu returns to the Courses menu
    function soloOrbDlg::onClose(%this)
    {
        if (%this.returnTo !$= "")
        {
            %to = %this.returnTo;
            %this.returnTo = "";
            %this.hide();
            %to.schedule(150, show);
            return;
        }
        Parent::onClose(%this);
    }

    // a multiplayer game started after a Courses round is not a Courses round
    function createServer(%serverType, %mission)
    {
        if (%serverType !$= "SinglePlayer")
        {
            $Game::customCourse = 0;
        }
        Parent::createServer(%serverType, %mission);
    }

    // the time a Courses round took, from the end of the countdown to the last target
    function handleCountdown(%start)
    {
        Parent::handleCountdown(%start);
        if (!%start && $Game::customCourse)
        {
            $Game::courseTargetCount = $Game::nbrTargets;
            $Game::courseSeconds = -1;
        }
    }

    function endRound(%aborted)
    {
        if ($Game::customCourse && $Game::roundInProgress && $Game::startTime > 0 && !%aborted && $Game::nbrTargets <= 0)
        {
            $Game::courseSeconds = $Sim::Time - $Game::startTime;
        }
        Parent::endRound(%aborted);
    }

    // the clock counts up during a Courses round, so the time is visible
    function playGui::finishCountdown(%this)
    {
        Parent::finishCountdown(%this);
        if (isCourseRound())
        {
            clockCtrl.reset();
            clockHud.show();
        }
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
        %ms = "";
        if ($Game::courseSeconds >= 0)
        {
            %ms = mFloor($Game::courseSeconds * 1000);      // only a round that hit every target has a time
        }
        %new = 0;
        %changed = 0;
        if (%score > $courseScore::best[%hash])
        {
            %new = 1;
            %changed = 1;
            $courseScore::best[%hash] = %score;
        }
        %newTime = 0;
        if (%ms !$= "" && %ms >= 1000 && ($courseScore::bestTime[%hash] $= "" || %ms < $courseScore::bestTime[%hash]))
        {
            %newTime = 1;
            %changed = 1;
            $courseScore::bestTime[%hash] = %ms;
        }
        if (%changed)
        {
            export("$courseScore::*", "~/client/courseScores.cs", 0);
        }
        %msg = %score @ " points";
        if (%ms !$= "")
        {
            %msg = %msg @ " in " @ courseClock(%ms);
        }
        if (!%new)
        {
            %msg = %msg @ " - best " @ $courseScore::best[%hash];
        }
        if (%newTime)
        {
            %msg = %msg @ " - new best time!";
        }
        commandToClient(%player, 'recordChallenge', -2, 0, %new || %newTime, "", %msg);
        if ($rankServerId > 0 && %hash !$= "" && %score > 0)
        {
            rankServer.postCourseScore(%hash, $Game::customCourseName, $rankServerId, %score, "", %ms);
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
        if (!isCourseRound())
        {
            Parent::showStartMatch(%this);
            return;
        }
        // not the Challenge text: that is what the panel would be sized for, and this one is a different length
        gameTipsText.clear();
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
        %bt = $courseScore::bestTime[$Game::customCourseHash];
        if (%bt !$= "" && %bt > 0)
        {
            %text = %text @ courseClock(%bt) @ "\n";
        }
        gameTipsText.setText(%text);
        gameTipsText.forceReflow();
        %this.show();                                   // sizes the panel to this text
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

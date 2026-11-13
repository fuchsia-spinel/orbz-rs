function buildCourseList()
{
    $Client::nbrCourses = 0;
    %filespec = "fps/data/missions/*.mis";
    for (%file = findFirstFile(%filespec); %file !$= ""; %file = findNextFile(%filespec))
    {
        if (strstr(%file, "CVS/") == -1 && strstr(%file, "common/") == -1)
        {
            loadCourseInfo(%file);
        }
    }
}

function loadCourseInfo(%fileName)
{
    %i = $Client::nbrCourses;
    %file =     new FileObject();;
    if (!%file.openForRead(%fileName))
    {
        return;
    }
    %inInfoBlock = 0;
    %missionInfoString = "";
    while (!%file.isEOF())
    {
        %line = %file.readLine();
        %line = trim(%line);
        if (%line $= "new ScriptObject(MissionInfo) {")
        {
            %inInfoBlock = 1;
        }
        else if (%inInfoBlock && %line $= "};")
        {
            %inInfoBlock = 0;
            %missionInfoString = %missionInfoString @ %line;
            break;
        }
        if (%inInfoBlock)
        {
            %missionInfoString = %missionInfoString @ %line @ " ";
        }
    }
    %file.close();
    if (%missionInfoString $= "")
    {
        return;
    }
    %course = "%course = " @ %missionInfoString;
    eval(%course);
    if (%course.sortIndex !$= "")
    {
        $Client::course[%i] =         new ScriptObject();;
        $Client::course[%i].name = %course.name;
        $Client::course[%i].image = %course.image;
        $Client::course[%i].size = %course.size;
        $Client::course[%i].sortIndex = %course.sortIndex;
        $Client::course[%i].demo = %course.demo;
        $Client::course[%i].fileName = %fileName;
        $Client::nbrCourses++;
    }
    %file.delete();
}

function dumpCourseCRCs()
{
    for (%i = 0; %i < $Client::nbrCourses; %i++)
    {
        %str = $Client::course[%i].name @ " [" @ getFileCRC($Client::course[%i].fileName) @ "]";
        warn(%str);
    }
}

function validateCoursesWithServerResponse()
{
    %str = $Client::course[$validateCourseIdx].name @ " [" @ getFileCRC($Client::course[$validateCourseIdx].fileName) @ "]";
    if (rankServer.retValue == -1)
    {
        error("FAIL - " @ %str);
    }
    else
    {
        warn("PASS - " @ %str);
    }
    $validateCourseIdx++;
    if ($validateCourseIdx < $Client::nbrCourses)
    {
        schedule(10, 0, validateCoursesWithServerSend);
    }
}

function validateCoursesWithServerSend()
{
    rankServer.getMap(getFileCRC($Client::course[$validateCourseIdx].fileName), $platform, "validateCoursesWithServerResponse();");
}

function validateCoursesWithServer()
{
    $validateCourseIdx = 0;
    validateCoursesWithServerSend();
}

function courseList_find(%sortIndex)
{
    for (%i = 0; %i < $Client::nbrCourses; %i++)
    {
        if ($Client::course[%i].sortIndex == %sortIndex)
        {
            return %i;
        }
    }
    return -1;
}

buildCourseList();

function clientCmdMissionStart(%unused)
{
}

function clientCmdMissionEnd(%unused)
{
    $lightingMission = 0;
    $sceneLighting::terminateLighting = 1;
}

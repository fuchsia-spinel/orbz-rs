// rankServer.cs -- orbz-rs replacement for fps/rankServer.cs
//
// What changed compared with the original script (everything else is verbatim):
//  * HTTPS only. The server is $pref::Net::RankServer ("https://host[:port]"); the engine refuses plain http://
//    and verifies the certificate chain and host name. The same server also hosts the master list.
//  * Login session. `validate` / `create` replies carry a session token as an extra 4th field. It is handed to the
//    engine with setAuthToken(); the engine then sends it (only to this server) with every later request, and
//    scripts never see it again. A "0^8" reply (login required / session expired) clears it.
//  * No more encrypt()/decrypt() of the payload: TLS protects it. (encrypt()/decrypt() still exist as console
//    functions, now XChaCha20-Poly1305.)
//  * Fails closed: with no server configured nothing is sent and the callback gets the usual "0^-1" result.

// $pref::Net::RankServer is set by `orbz --server https://host:8443` (or ORBZ_SERVER) or in the prefs file.

new HTTPObject(rankServer);

function rankServer::createAccount(%this, %name, %password, %email, %publisher, %callback)
{
    %query = "create^" @ %name @ "^" @ %password @ "^" @ %email @ "^" @ %publisher;
    %this.startRequest(%query, %callback);
}

function rankServer::validateAccount(%this, %name, %password, %callback)
{
    %query = "validate^" @ %name @ "^" @ %password;
    %this.startRequest(%query, %callback);
}

function rankServer::postMatch(%this, %crc, %platform, %duration, %rounds, %players, %scores, %callback)
{
    %query = "result^" @ %crc @ "^" @ %platform @ "^" @ %duration @ "^" @ %rounds @ "^" @ %players @ "^" @ %scores;
    %this.startRequest(%query, %callback);
}

// What a player (not the host) saw as the final scores of a match, for the server to compare with the host's result.
// %scores is "name^score^name^score..."; the course checksum is not known to a client, so 0 is sent.
function rankServer::postWitness(%this, %count, %scores, %callback)
{
    %query = "witness^0^" @ %count @ "^" @ %scores;
    %this.startRequest(%query, %callback);
}

function witnessResponse()
{
    // nothing to do: the report is for the server's own checks
}

function rankServer::sendPassword(%this, %name, %callback)
{
    %query = "getpass^" @ %name;
    %this.startRequest(%query, %callback);
}

function rankServer::getRanks(%this, %players, %callback)
{
    %query = "rank^" @ %players;
    %this.startRequest(%query, %callback);
}

function rankServer::getPlayerRange(%this, %top, %bottom, %callback)
{
    %query = "range^" @ %top @ "^" @ %bottom;
    %this.startRequest(%query, %callback);
}

function rankServer::lookupPlayer(%this, %playerId, %callback)
{
    %query = "lookup^" @ %playerId;
    %this.startRequest(%query, %callback);
}

function rankServer::getServerMessages(%this, %lastMessage, %callback)
{
    %query = "msgs^" @ %lastMessage;
    %this.startRequest(%query, %callback);
}

function rankServer::checkVersion(%this, %version, %platform, %msgId, %playCount, %publisherString, %isRegistered, %activation, %playCountOffline, %matchCountOnline, %matchCountSolo, %callback)
{
    if (%playCountOffline $= "")
    {
        %playCountOffline = 0;
    }
    if (%matchCountOnline $= "")
    {
        %matchCountOnline = 0;
    }
    if (%matchCountSolo $= "")
    {
        %matchCountSolo = 0;
    }
    if (%activation $= "")
    {
        %activation = 1;
    }
    %query = "ver^" @ %version @ "^" @ %platform @ "^" @ %msgId @ "^" @ %playCount @ "^" @ %publisherString @ "^" @ !%isRegistered @ "^" @ %activation @ "^" @ %playCountOffline @ "^" @ %matchCountOnline @ "^" @ %matchCountSolo;
    if (!$pref::Video::recorded)
    {
        %query = %query @ "^" @ $pref::Video::vendor @ "^" @ $pref::Video::renderer @ "^" @ $pref::Video::version;
    }
    %this.startRequest(%query, %callback);
}

function rankServer::postHighScore(%this, %crc, %platform, %player, %challenge, %score, %cap, %refresh, %callback)
{
    %query = "score^" @ %crc @ "^" @ %platform @ "^" @ %player @ "^" @ %challenge @ "^" @ %score @ "^" @ %cap @ "^" @ %refresh;
    %this.startRequest(%query, %callback);
}

function rankServer::updatePassword(%this, %playerId, %newPassword, %callback)
{
    %query = "chgpass^" @ %playerId @ "^" @ %newPassword;
    %this.startRequest(%query, %callback);
}

function rankServer::updateEmail(%this, %playerId, %newEmail, %callback)
{
    %query = "chgemail^" @ %playerId @ "^" @ %newEmail;
    %this.startRequest(%query, %callback);
}

function rankServer::getMap(%this, %crc, %platform, %callback)
{
    %query = "getmap^" @ %crc @ "^" @ %platform;
    %this.startRequest(%query, %callback);
}

function rankServer::startRequest(%this, %query, %callback, %timeout)
{
    if (%this.queryInProgress)
    {
        if (%this.rescheduleCount < 3)
        {
            %this.rescheduleCount++;
            %this.schedule(1000, startRequest, %query, %callback, %timeout);
            return;
        }
    }
    %this.callback = %callback;
    %this.queryInProgress = 1;
    %this.rescheduleCount = 0;
    if (%timeout)
    {
        %this.timeOutSchedule = %this.schedule(%timeout, onTimeout);
    }
    else
    {
        %this.timeOutSchedule = %this.schedule(6000, onTimeout);
    }
    if ($pref::Net::RankServer $= "")
    {
        error("rankServer: no server configured ($pref::Net::RankServer or --server)");
        %this.schedule(0, onServerUnavailable);
        return;
    }
    %this.pendingVerb = strlwr(getSection(%query, 0, "^"));
    %this.post($pref::Net::RankServer, "/v2/rank", "d=" @ %query);
}

// Sign-in replies are "1^id^rank^token": keep the token inside the engine, pass "1^id^rank" on to the game.
function rankServer::takeSession(%this, %reply)
{
    %ok = getSection(%reply, 0, "^") $= "1";
    if (%ok && (%this.pendingVerb $= "validate" || %this.pendingVerb $= "create"))
    {
        %token = getSection(%reply, 3, "^");
        if (%token !$= "" && setAuthToken(%token, $pref::Net::RankServer))
        {
            return getSection(%reply, 0, "^") @ "^" @ getSection(%reply, 1, "^") @ "^" @ getSection(%reply, 2, "^");
        }
        // a sign-in without a usable token is no sign-in: later requests would all be refused
        clearAuthToken();
        return "0^-1";
    }
    if (%reply $= "0^8")
    {
        clearAuthToken();
    }
    return %reply;
}

function rankServer::signOut(%this)
{
    if (hasAuthToken())
    {
        %this.startRequest("logout", "");
    }
    clearAuthToken();
}

function rankServer::cancelRequest(%this)
{
    cancel(%this.timeOutSchedule);
    %this.queryInProgress = 0;
}

function rankServer::onLine(%this, %line)
{
    %rh = "Response: ";
    %start = strstr(%line, %rh);
    if (%start < 0 || !%this.queryInProgress)
    {
        return;
    }
    %this.queryInProgress = 0;
    cancel(%this.timeOutSchedule);
    %this.retValue = %this.takeSession(strreplace(%line, %rh, ""));
    eval(%this.callback);
}

function rankServer::onServerUnavailable(%this)
{
    if (!%this.queryInProgress)
    {
        return;
    }
    %this.queryInProgress = 0;
    cancel(%this.timeOutSchedule);
    %this.retValue = "0^-1";
    eval(%this.callback);
}

function rankServer::onTimeout(%this)
{
    echo("<<<<< Response=TIMEOUT");
    %this.onServerUnavailable();
}

function rankServer::onDNSFailed(%this)
{
    %this.onServerUnavailable();
}

function rankServer::onConnectFailed(%this)
{
    %this.onServerUnavailable();
}

function rankServer::onDisconnect(%this)
{
    %this.onServerUnavailable();
}

function rankServer::onConnectRequest(%this, %unused1, %unused2)
{
}

function rankServer::onDNSResolved(%this)
{
}

function rankServer::onConnected(%this)
{
}

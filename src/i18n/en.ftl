language = Language
languageHelp = Choose the language used by Angelos.
systemDefault = System default
appearance = Appearance
languageName = English
agentCount = { $count ->
    [one] { $count } agent
    *[other] { $count } agents
    }

profile = Profile
general = General
providers = Providers
shortcuts = Shortcuts
terminal = Terminal
conversations = Conversations
notifications = Notifications
updates = Updates
diagnostics = Diagnostics
agents = Agents
application = Application
backToApp = Back to app
settings = Settings
searchSettings = Search settings
selectWorkspaceToStart = Select a workspace in the sidebar to get started.
addProject = Add project
createWorkspace = Create workspace
previousWorkspace = Previous workspace
nextWorkspace = Next workspace
agentUsage = Agent usage
agentUsageAndAccounts = Agent usage and accounts
refreshUsage = Refresh usage
refreshingUsage = Refreshing usage…
toggleUsageDisplay = Switch between remaining and used quota
accounts = Accounts
noAgentsConfigured = No agents configured
manageAccounts = Manage accounts…
usageUnavailable = Usage unavailable
remainingQuota = Remaining
usedQuota = Used
noActiveWindow = No active window
quotaResetting = Resetting
shortDays = { $count }d
shortHours = { $count }h
shortMinutes = { $count }m
quotaPercent = { $value }%
conversationTokens = Conversation tokens
waitingForProfileUsage = Waiting for profile usage data
contextWindowSize = Context window · { $size }
tokenTotals = { $total } total · { $last } last sample
inputTokenTotals = { $input } input · { $cached } cached
outputTokenTotals = { $output } output · { $reasoning } reasoning
tokenCount = { $count ->
    [one] { $count } token
   *[other] { $count } tokens
    }

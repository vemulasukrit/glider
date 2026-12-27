//! Talks to programs through COM, the door that Windows programs open for others. A few
//! lines of PowerShell do it, because PowerShell is on every PC.

use crate::programs::Com;

/// How to get hold of the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// Our own copy of the program, closed again at the end.
    Fresh,
    /// The one that the user has open. An error if there is none.
    Open,
    /// The open one, or else a new one that stays open for the user.
    Either,
}

/// The PowerShell that connects to the program, hands it the script, and tidies up.
///
/// Some programs, like SolidWorks, never start a second time but hand out the window that
/// the user is working in. That one must not be hidden or closed. Which one it is gets decided
/// by [`super::keeper`], before the program is touched and once more before it is closed.
pub fn wrapper(com: &Com, hold: Hold, runs: &str) -> String {
    let Com { name, first, quit, says, leave, .. } = com;
    let connect = match hold {
        Hold::Open => format!("$app = try {{ [Runtime.InteropServices.Marshal]::GetActiveObject('{name}') }} catch {{ throw 'The program is not open. Open it first, or it runs as administrator.' }}"),
        Hold::Either => format!("$app = New-Object -ComObject '{name}'"),
        Hold::Fresh => format!(
            "if ([IO.File]::Exists(\"$PSScriptRoot\\answer.stop\")) {{ throw 'Stopped.' }}
  $app = New-Object -ComObject '{name}'
  [Console]::WriteLine(\"glider:started {says}\")
  if ((Wait-Glider 'ours' 'theirs') -eq 'theirs') {{ throw 'The program is open or was just being opened, and it cannot run twice. Use open=true to work in that window, or ask the user to close it.' }}
  $gliderOurs = $true
  if ([IO.File]::Exists(\"$PSScriptRoot\\answer.stop\")) {{ throw 'Stopped.' }}"
        ),
    };
    format!(
        "$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$OutputEncoding = [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$code = 0
$app = $null
$gliderOurs = $false
function Wait-Glider($one, $other) {{
  while ($true) {{
    foreach ($word in $one, $other) {{ if ([IO.File]::Exists(\"$PSScriptRoot\\answer.$word\")) {{ return $word }} }}
    Start-Sleep -Milliseconds 15
  }}
}}
try {{
  {connect}
  {first}
  {runs}
}} catch {{
  $code = 1
  [Console]::WriteLine('Error: ' + $_.Exception.Message)
  if ($_.ScriptStackTrace -match 'script[.]ps1: line ([0-9]+)') {{
    $line = [int]$Matches[1]
    [Console]::WriteLine(\"Line $line of the script: \" + ([IO.File]::ReadAllLines(\"$PSScriptRoot/script.ps1\")[$line - 1]).Trim())
  }}
}} finally {{
  if ($gliderOurs) {{
    [Console]::WriteLine('glider:done')
    if ((Wait-Glider 'quit' 'leave') -eq 'quit') {{ try {{ $app.{quit}() }} catch {{ }} }} else {{ try {{ {leave} }} catch {{ }} }}
  }}
  if ($app -and [Runtime.InteropServices.Marshal]::IsComObject($app)) {{ [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($app) }}
}}
exit $code
"
    )
}

/// Text for PowerShell in single quotes, where nothing has a special meaning.
pub fn text(plain: &str) -> String {
    format!("'{}'", plain.replace('\'', "''"))
}

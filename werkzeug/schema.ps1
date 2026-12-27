# Prüft Anfragen an Exchange gegen das Schema von Microsoft. Aufruf über schema.py.
param([string]$Schema, [string]$Anfragen)
$satz = New-Object System.Xml.Schema.XmlSchemaSet
$satz.XmlResolver = New-Object System.Xml.XmlUrlResolver
foreach ($d in 'types.xsd', 'messages.xsd') {
    $e = New-Object System.Xml.XmlReaderSettings; $e.DtdProcessing = 'Ignore'
    $l = [System.Xml.XmlReader]::Create((Join-Path $Schema $d), $e); [void]$satz.Add([NullString]::Value, $l); $l.Close()
}
$satz.Compile()
$gut = 0; $arten = @{}; $schlecht = @()
foreach ($f in Get-ChildItem $Anfragen -Filter *.xml) {
    $x = New-Object System.Xml.XmlDocument; $x.PreserveWhitespace = $true; $x.LoadXml([IO.File]::ReadAllText($f.FullName))
    $n = New-Object System.Xml.XmlNamespaceManager $x.NameTable; $n.AddNamespace('s', 'http://schemas.xmlsoap.org/soap/envelope/')
    $falsch = @()
    foreach ($teil in $x.SelectNodes('/s:Envelope/s:Body/* | /s:Envelope/s:Header/*', $n)) {
        $e = New-Object System.Xml.XmlReaderSettings; $e.ValidationType = 'Schema'; $e.Schemas = $satz
        $e.ValidationFlags = 'ReportValidationWarnings'
        $script:meldung = @()
        $e.add_ValidationEventHandler({ param($s, $a) $script:meldung += $a.Message })
        $l = [System.Xml.XmlReader]::Create((New-Object IO.StringReader $teil.OuterXml), $e)
        while ($l.Read()) {}
        $l.Close(); $falsch += $script:meldung
        if ($teil.ParentNode.LocalName -eq 'Body') { $arten[$teil.LocalName] = 1 + $arten[$teil.LocalName] }
    }
    if ($falsch) { $schlecht += "$($f.Name): $($falsch -join ' | ')" } else { $gut++ }
}
$schlecht | Select-Object -First 40
"Arten: " + (($arten.GetEnumerator() | Sort-Object Name | ForEach-Object { "$($_.Name) $($_.Value)" }) -join ', ')
"Anfragen: $gut gut, $($schlecht.Count) falsch"
exit [int]($schlecht.Count -gt 0 -or $gut -eq 0)

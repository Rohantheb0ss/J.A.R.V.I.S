$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$limit = 'DOCUMENT_LIMIT'
$bad = 'DOCUMENT_INVALID'
function emit($text) {
    $out = [Console]::OpenStandardOutput()
    $bytes = [Text.Encoding]::UTF8.GetBytes($text)
    $out.Write($bytes, 0, $bytes.Length)
    $out.Flush()
}
function xml($name, [bool]$required = $true) {
    $entry = $entries[$name]
    if ($null -eq $entry) {
        if ($required) { throw $bad }
        return $null
    }
    $budget.Xml += $entry.Length
    if ($entry.Length -gt 2097152 -or $budget.Xml -gt 12582912) { throw $limit }
    $settings = New-Object System.Xml.XmlReaderSettings
    $settings.DtdProcessing = [System.Xml.DtdProcessing]::Prohibit
    $settings.XmlResolver = $null
    $settings.MaxCharactersInDocument = 2097152
    $settings.MaxCharactersFromEntities = 4096
    $settings.CloseInput = $true
    $reader = [System.Xml.XmlReader]::Create($entry.Open(), $settings)
    try {
        $doc = New-Object System.Xml.XmlDocument
        $doc.XmlResolver = $null
        $doc.Load($reader)
        return ,$doc
    } finally { $reader.Dispose() }
}
function part($owner, $target) {
    if (!$target -or $target -notmatch '^[A-Za-z0-9_./-]+$' -or $target.StartsWith('//')) { throw $bad }
    $parts = New-Object 'System.Collections.Generic.List[string]'
    if (!$target.StartsWith('/')) {
        foreach ($segment in $owner.Split('/')) { $parts.Add($segment) }
        $parts.RemoveAt($parts.Count - 1)
    }
    foreach ($segment in $target.TrimStart('/').Split('/')) {
        if ($segment -eq '..') {
            if (!$parts.Count) { throw $bad }
            $parts.RemoveAt($parts.Count - 1)
        } elseif ($segment -eq '' -or $segment -eq '.') { throw $bad }
        else { $parts.Add($segment) }
    }
    return ($parts -join '/')
}
function rels($name) {
    $slash = $name.LastIndexOf('/')
    $prefix = if ($slash -lt 0) { '' } else { $name.Substring(0, $slash + 1) }
    $relsDoc = xml ($prefix + '_rels/' + $name.Substring($slash + 1) + '.rels') $false
    $map = @{}
    if ($null -ne $relsDoc) {
        foreach ($rel in $relsDoc.DocumentElement.SelectNodes("./*[local-name()='Relationship']")) {
            $id = $rel.GetAttribute('Id')
            if (!$id -or $map.ContainsKey($id)) { throw $bad }
            $map[$id] = $rel
        }
    }
    return $map
}
function relationship($map, $id, $type, $owner) {
    $rel = $map[$id]
    if ($null -eq $rel -or $rel.GetAttribute('TargetMode') -eq 'External' -or
        !$rel.GetAttribute('Type').EndsWith('/' + $type, [StringComparison]::Ordinal)) { throw $bad }
    return (part $owner ($rel.GetAttribute('Target')))
}
function relationshipId($node) {
    foreach ($a in $node.Attributes) {
        if ($a.LocalName -ceq 'id' -and $a.NamespaceURI.EndsWith('/relationships')) { return $a.Value }
    }
    throw $bad
}
function attr($node, $name) {
    foreach ($a in $node.Attributes) {
        if ($a.LocalName -ceq $name) { return $a.Value }
    }
    return ''
}
function inlineText($node) {
    $texts = foreach ($t in $node.SelectNodes(".//*[local-name()='t' and not(ancestor::*[local-name()='rPh' or local-name()='del'])]")) {
        $t.InnerText
    }
    return ($texts -join '')
}
function add($record) {
    $budget.Text += $record.text.Length
    if ($record.text.Length -gt 12288 -or $budget.Text -gt 2097152 -or $blocks.Count -ge 24000) { throw $limit }
    $blocks.Add($record)
}
function word($name) {
    $doc = xml $name
    $body = $doc.SelectSingleNode("/*[local-name()='document']/*[local-name()='body']")
    if ($null -eq $body) { throw $bad }
    $section = $null
    $table = 0
    $block = 0
    $paragraphs = 0
    foreach ($node in $body.SelectNodes(".//*[ (local-name()='p' or local-name()='tbl') and not(ancestor::*[local-name()='tbl' or local-name()='del' or local-name()='txbxContent'])]")) {
        $block += 1
        if ($node.LocalName -eq 'p') {
            $paragraphs += 1
            $text = inlineText $node
            $element = 'paragraph'
            $style = $node.SelectSingleNode("./*[local-name()='pPr']/*[local-name()='pStyle']")
            $outline = $node.SelectSingleNode("./*[local-name()='pPr']/*[local-name()='outlineLvl']")
            if (($null -ne $style -and (attr $style 'val') -match '^Heading[1-9]$') -or
                ($null -ne $outline -and (attr $outline 'val') -match '^[0-8]$')) {
                if ($text.Length -gt 240) { throw $limit }
                $section = $text
                $element = 'heading'
            } elseif ($node.SelectSingleNode("./*[local-name()='pPr']/*[local-name()='numPr']")) {
                $element = 'list_item'
            }
            if ($text.Trim()) {
                add @{location=@{kind='word';block=$block;section=$section;element=$element;table=$null;row=$null};text=$text}
            }
        } else {
            $table += 1
            $row = 0
            foreach ($tr in $node.SelectNodes("./*[local-name()='tr']")) {
                $row += 1
                $fields = @(foreach ($tc in $tr.SelectNodes("./*[local-name()='tc']")) {
                    ( @(foreach ($p in $tc.SelectNodes("./*[local-name()='p']")) { inlineText $p }) -join ' / ' )
                })
                add @{location=@{kind='word';block=$block;section=$section;element='table_row';table=$table;row=$row};text=($fields -join ' | ');fields=$fields}
            }
        }
    }
    return @{paragraphs=$paragraphs;tables=$table}
}
function workbook($name) {
    $doc = xml $name
    $map = rels $name
    $strings = @()
    $stringParts = @($map.Values | Where-Object { $_.GetAttribute('Type').EndsWith('/sharedStrings') })
    if ($stringParts.Count -gt 1) { throw $bad }
    if ($stringParts.Count -eq 1) {
        $path = relationship $map ($stringParts[0].GetAttribute('Id')) 'sharedStrings' $name
        $shared = xml $path
        $strings = @(foreach ($si in $shared.DocumentElement.SelectNodes("./*[local-name()='si']")) { inlineText $si })
    }
    $sheets = @(foreach ($sheet in $doc.SelectNodes("/*[local-name()='workbook']/*[local-name()='sheets']/*[local-name()='sheet']")) {
        $sheetName = $sheet.GetAttribute('name')
        if (!$sheetName -or $sheetName.Length -gt 31) { throw $bad }
        $owner = relationship $map (relationshipId $sheet) 'worksheet' $name
        $worksheet = xml $owner
        $rows = 0
        $columns = 0
        $first = $null
        $seen = @{}
        foreach ($node in $worksheet.SelectNodes("/*[local-name()='worksheet']/*[local-name()='sheetData']/*[local-name()='row']/*[local-name()='c']")) {
            $cn = $node.GetAttribute('r')
            if ($cn -cnotmatch '^([A-Z]{1,3})([1-9][0-9]{0,6})$' -or $seen.ContainsKey($cn)) { throw $bad }
            $col = 0
            foreach ($letter in $Matches[1].ToCharArray()) { $col = $col * 26 + ([int]$letter - 64) }
            $row = [int]$Matches[2]
            if ($row -gt 1048576 -or $col -gt 16384) { throw $bad }
            $seen[$cn] = $true
            if ($seen.Count -gt 24000) { throw $limit }
            $v = $node.SelectSingleNode("./*[local-name()='v']")
            $f = $node.SelectSingleNode("./*[local-name()='f']")
            $type = $node.GetAttribute('t')
            $value = $null
            if ($type -eq 'inlineStr') { $value = inlineText $node }
            elseif ($null -ne $v -and $v.InnerText -ne '') {
                $raw = $v.InnerText
                switch ($type) {
                    's' {
                        $i = 0
                        if (![int]::TryParse($raw, [ref]$i) -or $i -lt 0 -or $i -ge $strings.Count) { throw $bad }
                        $value = $strings[$i]
                    }
                    'b' {
                        if ($raw -notin @('0', '1')) { throw $bad }
                        $value = ($raw -eq '1')
                    }
                    { $_ -in @('', 'n') } {
                        $numeric = [double]0
                        $validNumber = [double]::TryParse($raw, [Globalization.NumberStyles]::Float, [Globalization.CultureInfo]::InvariantCulture, [ref]$numeric)
                        if (!$validNumber -or [double]::IsInfinity($numeric) -or [double]::IsNaN($numeric)) { throw $bad }
                        $value = $numeric
                    }
                    default { $value = $raw }
                }
            }
            if ($null -eq $value -and $null -eq $f) { continue }
            $formula = if ($null -ne $f) { $f.InnerText } else { $null }
            $text = [string]$value
            if ($null -ne $formula -and $formula -ne '') { $text += (' =' + $formula) }
            $rows = [Math]::Max($rows, $row)
            $columns = [Math]::Max($columns, $col)
            if ($null -eq $first -or $row -lt $first) { $first = $row }
            add @{location=@{kind='cell';sheet=$sheetName;row=$row;column=$col;cell=$cn};text=$text;value=$value;formula=$formula}
        }
        $tables = @(foreach ($ref in $worksheet.SelectNodes("/*[local-name()='worksheet']/*[local-name()='tableParts']/*[local-name()='tablePart']")) {
            if (!$tableMap -or $tableOwner -ne $owner) { $tableMap = rels $owner; $tableOwner = $owner }
            $tableDoc = xml (relationship $tableMap (relationshipId $ref) 'table' $owner)
            $root = $tableDoc.DocumentElement
            if ($root.LocalName -cne 'table') { throw $bad }
            $headers = @(foreach ($column in $root.SelectNodes("./*[local-name()='tableColumns']/*[local-name()='tableColumn']")) { $column.GetAttribute('name') })
            @{name=$root.GetAttribute('displayName');cells=$root.GetAttribute('ref');headers=$headers}
        })
        @{name=$sheetName;rows=$rows;columns=$columns;first_populated_row=$first;tables=$tables}
    })
    if (!$sheets.Count) { throw $bad }
    return @{sheets=$sheets;warnings=@('Formula text and cached values are reported when stored. Formulas are never recalculated. Numeric dates are reported as stored serials.')}
}
try {
    Add-Type -AssemblyName System.IO.Compression
    $stream = New-Object IO.MemoryStream
    $stdin = [Console]::OpenStandardInput()
    $buffer = New-Object byte[] 32768
    while (($n = $stdin.Read($buffer, 0, $buffer.Length)) -gt 0) {
        if ($stream.Length + $n -gt 12582912) { throw $limit }
        $stream.Write($buffer, 0, $n)
    }
    $stream.Position = 0
    $zip = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Read)
    $entries = @{}
    if ($zip.Entries.Count -gt 2000) { throw $limit }
    foreach ($entry in $zip.Entries) {
        if ($entries.ContainsKey($entry.FullName)) { throw $bad }
        $entries[$entry.FullName] = $entry
    }
    $budget = @{Xml=[long]0; Text=[long]0}
    $blocks = New-Object 'System.Collections.Generic.List[object]'
    $root = rels ''
    $documents = @($root.Values | Where-Object { $_.GetAttribute('Type').EndsWith('/officeDocument') })
    if ($documents.Count -ne 1) { throw $bad }
    $name = relationship $root ($documents[0].GetAttribute('Id')) 'officeDocument' ''
    $details = if ($env:JARVIS_DOCUMENT_FORMAT -eq 'docx') { word $name } else { workbook $name }
    emit (ConvertTo-Json -InputObject @{details=$details;blocks=$blocks.ToArray()} -Depth 12 -Compress)
} catch {
    if ($_.Exception.Message -eq $limit) { emit 'L' } else { emit 'E' }
} finally {
    if ($null -ne $zip) { $zip.Dispose() }
    if ($null -ne $stream) { $stream.Dispose() }
}

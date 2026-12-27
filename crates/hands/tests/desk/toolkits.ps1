# A window made with Windows Forms or with WPF, the two toolkits most business programs
# are built with. Writes down what really happened to it, one line each.
param([string]$Kind = "forms")

function Say($text) { [Console]::Out.WriteLine($text); [Console]::Out.Flush() }

if ($Kind -eq "forms") {
    Add-Type -AssemblyName System.Windows.Forms
    # Shown without taking the keyboard.
    Add-Type -ReferencedAssemblies System.Windows.Forms -TypeDefinition 'public class Quiet : System.Windows.Forms.Form { protected override bool ShowWithoutActivation { get { return true; } } }'
    $w = New-Object Quiet
    $w.Text = "Glider forms window"; $w.Width = 520; $w.Height = 420
    function Add($control, $x, $y, $width) { $control.Left = $x; $control.Top = $y; $control.Width = $width; $w.Controls.Add($control); $control }
    $label = Add (New-Object System.Windows.Forms.Label) 10 13 80; $label.Text = "Client"
    $name = Add (New-Object System.Windows.Forms.TextBox) 100 10 200; $name.AccessibleName = "Client"
    $name.add_TextChanged({ Say "client shows $($name.Text)" })
    $name.add_Validated({ Say "client saved $($name.Text)" })
    $save = Add (New-Object System.Windows.Forms.Button) 320 9 90; $save.Text = "Save"
    $save.add_Click({ Say "saved" })
    $news = Add (New-Object System.Windows.Forms.CheckBox) 10 50 200; $news.Text = "Send me news"
    $news.add_CheckedChanged({ Say "news $($news.Checked)" })
    $label = Add (New-Object System.Windows.Forms.Label) 10 93 80; $label.Text = "Country"
    $country = Add (New-Object System.Windows.Forms.ComboBox) 100 90 200; $country.AccessibleName = "Country"; $country.DropDownStyle = "DropDownList"
    [void]$country.Items.AddRange(@("Brazil", "India", "Japan"))
    $country.add_SelectedIndexChanged({ Say "country $($country.SelectedItem)" })
    $list = Add (New-Object System.Windows.Forms.ListBox) 10 130 200; $list.AccessibleName = "Fruit"; $list.Height = 80
    1..30 | ForEach-Object { [void]$list.Items.Add("Fruit $_") }
    $list.add_SelectedIndexChanged({ Say "fruit $($list.SelectedItem)" })
    $label = Add (New-Object System.Windows.Forms.Label) 230 133 60; $label.Text = "Amount"
    $count = Add (New-Object System.Windows.Forms.NumericUpDown) 300 130 100; $count.AccessibleName = "Amount"
    $count.add_ValueChanged({ Say "amount $($count.Value)" })
    $w.add_Shown({ Say "ready $($w.Handle)" })
    [System.Windows.Forms.Application]::Run($w)
} else {
    Add-Type -AssemblyName PresentationFramework
    [xml]$look = @"
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
        Title="Glider wpf window" Width="520" Height="420" ShowActivated="False">
  <StackPanel Margin="10">
    <DockPanel><Label Content="Client" Target="{Binding ElementName=client}"/><TextBox x:Name="client" AutomationProperties.Name="Client"/></DockPanel>
    <Button x:Name="save" Content="Save" Width="90"/>
    <CheckBox x:Name="news" Content="Send me news"/>
    <ComboBox x:Name="country" AutomationProperties.Name="Country"><ComboBoxItem>Brazil</ComboBoxItem><ComboBoxItem>India</ComboBoxItem><ComboBoxItem>Japan</ComboBoxItem></ComboBox>
    <Slider x:Name="loud" AutomationProperties.Name="Loudness" Minimum="0" Maximum="10"/>
    <ListBox x:Name="fruit" AutomationProperties.Name="Fruit" Height="100"/>
  </StackPanel>
</Window>
"@
    $w = [Windows.Markup.XamlReader]::Load((New-Object System.Xml.XmlNodeReader $look))
    $client = $w.FindName("client"); $save = $w.FindName("save"); $news = $w.FindName("news")
    $country = $w.FindName("country"); $loud = $w.FindName("loud"); $fruit = $w.FindName("fruit")
    1..60 | ForEach-Object { [void]$fruit.Items.Add("Fruit $_") }
    $client.add_TextChanged({ Say "client shows $($client.Text)" })
    $client.add_LostFocus({ Say "client saved $($client.Text)" })
    $save.add_Click({ Say "saved" })
    # WPF raises no Click when a program asks for the switch, as screen readers do.
    $news.add_Checked({ Say "news True" }); $news.add_Unchecked({ Say "news False" })
    $country.add_SelectionChanged({ Say "country $($country.SelectedItem.Content)" })
    $loud.add_ValueChanged({ Say "loudness $($loud.Value)" })
    $fruit.add_SelectionChanged({ Say "fruit $($fruit.SelectedItem)" })
    $w.add_ContentRendered({ Say "ready $((New-Object System.Windows.Interop.WindowInteropHelper $w).Handle)" })
    [void]$w.ShowDialog()
}

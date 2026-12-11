# Feature-Ideen (beim Umschreiben aufgefallen)

Nur Ideen, nichts davon ist umgesetzt. Die Rust-Fassung bleibt zuerst 1:1 bei der Electron-Fassung.

- **Druckempfindlicher Radierer**: Der Radius könnte mit dem Stiftdruck wachsen (fester drücken = breiter radieren). Die Druckdaten kommen jetzt ungefiltert an.
- **Neigung für den Marker**: winit liefert die Stiftneigung. Ein schräg gehaltener Marker könnte breiter zeichnen, wie ein echter Textmarker.
- **Teil-Radierer**: Statt ganzer Striche nur den berührten Teil löschen, also den Strich an der Stelle teilen. Das GPU-Netz pro Strich macht das günstig.
- **Tinte glätten nach dem Absetzen**: Optional ein „Formerkennung light“: grob gezeichnete Linien, Kreise und Rechtecke beim Absetzen in saubere Formen umwandeln (Halten am Ende des Strichs).
- **Seitenvorschau in der Seitenliste**: Mit dem GPU-Renderer ist eine kleine Vorschau der Tinte pro Seite fast gratis.
- **Mehrere Fenster**: Eine zweite Seite nebeneinander öffnen (z. B. Aufgabe links, Notizen rechts). Mit der eigenen Fensterschicht ist das jetzt machbar.
- **Präsentationsmodus**: Seite im Vollbild, Stift als Laserpointer (Striche verblassen nach 2 s).
- **Offline-Handschrifterkennung**: Für die Suche in Handschrift ohne KI-Dienst (z. B. ein kleines ONNX-Modell). Die Suche würde dann auch ohne Ollama Handschrift finden.
- **Speicherverbrauch anzeigen** in „Datei → Informationen“, damit man den Effizienzgewinn sieht.

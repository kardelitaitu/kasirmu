# Hardware Assets - Beta Retail (beta-retail)

This directory holds the brand's print artwork. It is prepared ahead of the
feature, not wired into it: nothing in the app loads these PNGs today, and the
USB printer driver records logo upload as an ESC/POS command it does not yet
implement. Treat the specs below as the contract a receipt logo must meet,
not as assets the app is already printing.

## Expected files

| File | Description | Spec |
|------|-------------|------|
| receipt-logo-58mm.png | 1-bit monochrome bitmap for 58mm thermal printers | 384x100 px |
| receipt-logo-80mm.png | 1-bit monochrome bitmap for 80mm thermal printers | 576x150 px |
| invoice-watermark.png | Subtle watermark for backend PDF invoices | 512x512 px |

## Generation

To generate receipt bitmaps from the master source icon:

```powershell
# Requires ImageMagick
magick convert assets/source-icon.png -resize 384x100! -threshold 50% assets/branding/beta-retail/hardware/receipt-logo-58mm.png
magick convert assets/source-icon.png -resize 576x150! -threshold 50% assets/branding/beta-retail/hardware/receipt-logo-80mm.png
```